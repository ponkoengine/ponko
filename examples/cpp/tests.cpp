#include "ponko.hpp"
#include <string_view>
#include <algorithm>
#include <chrono>
#include <cmath>
#include <atomic>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <future>
#include <fstream>
#include <iostream>
#include <limits>
#include <optional>
#include <string>
#include <thread>
#include <mutex>
#include <condition_variable>
#include <type_traits>
#include <vector>
#define CHECK(...) do { if (!(__VA_ARGS__)) { std::cerr << "failed: " #__VA_ARGS__ << " (line " << __LINE__ << ")\n"; std::abort(); } } while (false)
struct Pos { float x, y; };
struct Vel { float x, y; };
struct Tag {};
namespace game { struct Health { float value; }; }
namespace other { struct Health { int value; }; }
PONKO_COUNT_CPP_ALLOCATIONS
// The wrapper throws the engine's message; an argument the engine refused says so
// (a panic would say "panicked").
template<class F> void throws_invalid(F f, const char* what) {
    bool caught = false;
    try { f(); } catch (const std::exception& e) {
        std::string message = e.what();
        caught = message.find(what) != std::string::npos && message.find("panic") == std::string::npos;
    }
    CHECK(caught);
}
template<class F> void throws(F f) { bool caught = false; try { f(); } catch (const std::exception&) { caught = true; } CHECK(caught); }
template<class F> void throws_kind(F f, PonkoErrorKind kind) { bool caught = false; try { f(); } catch (const ponko::error& e) { caught = e.kind() == kind; } CHECK(caught); }

// ponko.hpp checks the library's ABI version against the header's macro when the
// first game or world is made, and says so clearly when they differ.
static void abi_version_is_checked() {
    CHECK(ponko_abi_version() == PONKO_ABI_VERSION);
    ponko::detail::check_abi_version(PONKO_ABI_VERSION, ponko_abi_version());
    ponko::detail::check_abi_version();
    bool caught = false;
    try { ponko::detail::check_abi_version(PONKO_ABI_VERSION, PONKO_ABI_VERSION + 1); }
    catch (const ponko::error& e) {
        const std::string message = e.what();
        caught = e.kind() == PONKO_ERROR_UNSUPPORTED && message.find("ABI version " + std::to_string(PONKO_ABI_VERSION + 1)) != std::string::npos &&
                 message.find("expects version " + std::to_string(PONKO_ABI_VERSION)) != std::string::npos;
    }
    CHECK(caught);
    // The real constructors pass the same check.
    ponko::world w;
    ponko::game g("abi", 64, 64);
}

static void worlds() {
    static_assert(!std::is_copy_constructible<ponko::world>::value, "world owns its handle");
    ponko::world a;
    auto e = a.spawn(Pos{1, 2}, Vel{3, 4});
    CHECK(a.size() == 1 && a.alive(e));
    a.each([&](ponko::entity id, Pos& p, const Vel& v) { p.x += v.x; CHECK(id == e); });
    CHECK(a.get<Pos>(e).x == 4);
    a.query<Pos, Vel>([&](auto chunk) {
        CHECK(chunk.size() == 1);
        auto [ps, vs] = chunk.columns();
        ps[0].y += vs[0].y;
        CHECK(chunk.entity(0) == e);
        throws([&] { (void)chunk.entity(1); });
    });
    CHECK(a.get<Pos>(e).y == 6);
    a.set(e, Pos{9, 8}); CHECK(a.get<Pos>(e).y == 8);
    // try_get, has, add and remove.
    CHECK(!a.has<Tag>(e) && !a.try_get<Tag>(e));
    a.set(e, Tag{}); CHECK(a.has<Tag>(e));
    CHECK(a.count<Pos>() == 1 && a.count<Pos, Tag>() == 1 && a.count<Vel, Tag>() == 1);
    a.remove<Tag>(e); CHECK(!a.has<Tag>(e) && a.count<Pos, Tag>() == 0);
    throws([&] { (void)a.get<Tag>(e); });
    // A function object works as well as a lambda.
    struct Move { void operator()(Pos& p, const Vel& v) const { p.x += v.x; } };
    a.each(Move{}); CHECK(a.get<Pos>(e).x == 12);
    // Exceptions from callbacks come out unchanged; world calls inside a loop throw.
    bool original_exception = false;
    try { a.each([](Pos&) { throw std::runtime_error("callback"); }); }
    catch (const std::runtime_error& error) { original_exception = std::string(error.what()) == "callback"; }
    CHECK(original_exception);
    throws([&] { a.each([&](Pos&) { (void)a.size(); }); });
    throws([&] { a.query<Pos, Pos>([](auto) {}); });
    // Moving worlds keeps entities and component ids.
    ponko::world c(std::move(a)); CHECK(c.get<Pos>(e).x == 12);
    throws([&] { (void)a.size(); });
    ponko::world b;
    b = std::move(c); CHECK(b.get<Pos>(e).x == 12);
    b.remove<Vel>(e); throws([&] { (void)b.get<Vel>(e); });
    b.despawn(e); CHECK(!b.alive(e)); throws([&] { b.despawn(e); });
    CHECK(!b.try_get<Pos>(e));
}

static void names_and_reflection() {
    // Components are named after their C++ type, namespaces included.
    CHECK(ponko::detail::type_name<game::Health>() == "game::Health");
    CHECK(ponko::detail::type_name<Pos>() == "Pos");
    ponko::world w;
    w.reflect<game::Health>({ponko::field("value", &game::Health::value)});
    auto e = w.spawn(game::Health{5}, other::Health{7});
    CHECK(w.get<game::Health>(e).value == 5 && w.get<other::Health>(e).value == 7);
    const std::string saved = w.save();
    CHECK(saved.find("\"game::Health\":{\"value\":5.0}") != std::string::npos);
    w.set(e, game::Health{1});
    w.load(saved);
    CHECK(w.get<game::Health>(e).value == 5);
    // A chosen name must come before first use, and can't be taken twice.
    ponko::world n;
    n.reflect<Vel>("Velocity", {ponko::field("x", &Vel::x), ponko::field("y", &Vel::y)});
    n.spawn(Vel{1, 2});
    CHECK(n.save().find("\"Velocity\":{\"x\":1.0,\"y\":2.0}") != std::string::npos);
    throws([&] { n.reflect<Pos>("Velocity", {ponko::field("x", &Pos::x)}); });
    n.spawn(Pos{});
    throws([&] { n.reflect<Pos>("Position", {ponko::field("x", &Pos::x)}); });
}

namespace game { struct Score { std::uint32_t red, blue; }; struct Tally { std::uint32_t n; }; struct Item { char name[16]; std::uint32_t count; }; }
static void resources() {
    ponko::world w;
    CHECK(!w.try_resource<game::Score>());
    throws([&] { w.resource<game::Score>(); });
    w.set_resource(game::Score{1, 2});
    CHECK(w.resource<game::Score>().red == 1 && w.resource<game::Score>().blue == 2);
    w.set_resource(game::Score{3, 2});
    CHECK(w.resource<game::Score>().red == 3);
    // Described, it's saved with the entities and loaded back.
    w.reflect_resource<game::Score>({ponko::field("red", &game::Score::red), ponko::field("blue", &game::Score::blue)});
    const std::string saved = w.save();
    CHECK(saved.find("\"game::Score\":{\"blue\":2,\"red\":3}") != std::string::npos);
    const std::uint64_t hash = w.hash();
    w.set_resource(game::Score{0, 0});
    CHECK(w.hash() != hash);
    w.load(saved);
    CHECK(w.resource<game::Score>().red == 3);
    CHECK(w.hash() == hash);
    CHECK(w.remove_resource<game::Score>());
    CHECK(!w.remove_resource<game::Score>());
    CHECK(!w.try_resource<game::Score>());
    // As JSON text: what a save file holds. Missing, it's not found; set, it's added.
    throws_kind([&] { w.resource_json<game::Score>(); }, PONKO_ERROR_NOT_FOUND);
    w.set_resource_json<game::Score>(R"({"red": 4, "blue": 5})");
    CHECK(w.resource<game::Score>().red == 4 && w.resource<game::Score>().blue == 5);
    CHECK(w.resource_json<game::Score>().find("\"red\": 4") != std::string::npos);
    // A file without a field keeps the field; a damaged one changes nothing.
    w.set_resource_json<game::Score>(R"({"blue": 6})");
    CHECK(w.resource<game::Score>().red == 4 && w.resource<game::Score>().blue == 6);
    throws_kind([&] { w.set_resource_json<game::Score>(R"({"red": )"); }, PONKO_ERROR_JSON);
    throws_kind([&] { w.set_resource_json<game::Score>(R"({"red": "many"})"); }, PONKO_ERROR_JSON);
    CHECK(w.resource<game::Score>().red == 4 && w.resource<game::Score>().blue == 6);
    // Not reflected: nothing to read or write it by.
    throws_kind([&] { w.set_resource_json<game::Tally>(R"({"n": 1})"); }, PONKO_ERROR_NOT_FOUND);
    // A text in a char array is a string.
    w.reflect_resource<game::Item>({ponko::field("name", &game::Item::name), ponko::field("count", &game::Item::count)});
    w.set_resource(game::Item{"key", 2});
    const std::string item = w.save();
    CHECK(item.find("\"name\":\"key\"") != std::string::npos);
    w.set_resource(game::Item{"another thing", 1});
    w.load(item);
    CHECK(std::string(w.resource<game::Item>().name) == "key" && w.resource<game::Item>().count == 2);
    throws_kind([&] { w.set_resource_json<game::Item>(R"({"name": "sixteen letters."})"); }, PONKO_ERROR_JSON);
    CHECK(std::string(w.resource<game::Item>().name) == "key");
}

// `edit` changes a resource or a component in place, all or nothing.
static void edits() {
    ponko::world w;
    throws([&] { w.edit<game::Tally>([](game::Tally&) {}); });
    CHECK(!w.try_edit<game::Tally>([](game::Tally&) {}));
    w.set_resource(game::Tally{1});
    w.edit<game::Tally>([](game::Tally& t) { t.n += 1; });
    CHECK(w.resource<game::Tally>().n == 2);
    throws([&] { w.edit<game::Tally>([](game::Tally& t) { t.n = 9; throw std::runtime_error("no"); }); });
    CHECK(w.resource<game::Tally>().n == 2);
    // An edit inside of an edit of the same value would lose its change.
    throws([&] { w.edit<game::Tally>([&](game::Tally&) { w.edit<game::Tally>([](game::Tally&) {}); }); });
    const auto a = w.spawn(game::Health{5}), b = w.spawn(game::Health{7});
    w.edit<game::Health>(a, [&](game::Health& h) {
        w.edit<game::Health>(b, [&](game::Health& other) { other.value -= 2; });
        h.value -= 1;
    });
    CHECK(w.get<game::Health>(a).value == 4 && w.get<game::Health>(b).value == 5);
    w.despawn(a);
    throws_kind([&] { w.edit<game::Health>(a, [](game::Health&) {}); }, PONKO_ERROR_NOT_FOUND);
    CHECK(!w.try_edit<game::Health>(a, [](game::Health&) {}));
    // A collider keeps what `set` would take from it.
    w.set(b, ponko::polygon_collider({{0, 0}, {10, 0}, {0, 10}}));
    w.edit<ponko::collider>(b, [](ponko::collider& c) { c.friction = 0.25f; });
    CHECK(w.collider_points(b).size() == 3 && w.get<ponko::collider>(b).friction == 0.25f);
}

// Colours and vectors.
static void colors_and_vectors() {
    static_assert(ponko::hex(0xFF0000).r == 1.0f && ponko::with_alpha(ponko::hex(0), 0.5f).a == 0.5f, "in constants too");
    const auto same = [](ponko::color a, ponko::color b) { return ponko::to_string(a) == ponko::to_string(b); };
    CHECK(ponko::to_string(ponko::hex(0xE8D5A3)) == "#e8d5a3" && ponko::to_string(ponko::hex_rgba(0x11223344)) == "#11223344");
    CHECK(same(*ponko::parse_color("#e8d5a3"), ponko::hex(0xE8D5A3)) && same(*ponko::parse_color("f80"), ponko::hex(0xFF8800)));
    CHECK(same(*ponko::parse_color("#11223344"), ponko::hex_rgba(0x11223344)));
    CHECK(ponko::parse_color("red").kind() == PONKO_ERROR_INVALID && !ponko::parse_color("#12345"));
    CHECK(same(ponko::lerp(ponko::colors::black, ponko::colors::white, 0.5f), ponko::colors::gray));
    const ponko::vec2 a{0, 0}, b{3, 4};
    CHECK(ponko::distance(a, b) == 5 && ponko::lerp(a, b, 0.5f) == ponko::vec2{1.5f, 2});
    CHECK(ponko::move_towards(a, b, 10) == b && ponko::distance(a, ponko::move_towards(a, b, 1)) < 1.001f);
    CHECK(ponko::move_towards(5.0f, 1.0f, 3) == 2 && ponko::length(ponko::clamp_length(b, 1)) < 1.001f && ponko::clamp_length(b, 9) == b);
    CHECK(ponko::clamp(b, {0, 0}, {1, 9}) == ponko::vec2{1, 4} && ponko::cross({1, 0, 0}, {0, 1, 0}) == ponko::vec3{0, 0, 1});
    char name[4] = "";
    ponko::set_text(name, "key");
    CHECK(std::string(name) == "key");
    throws([&] { ponko::set_text(name, "keys"); });
}

namespace game { struct Progress { std::uint32_t best, wins; }; }
// The best score in the player's storage, saved and loaded as JSON (Rust `Storage::write_json`/`read_json`).
static void saves_as_json() {
    const auto dir = std::filesystem::temp_directory_path() / "ponko-cpp-saves-json";
    std::filesystem::remove_all(dir);
    const std::string folder = dir.string();
    auto reflect = [](ponko::world_view w) {
        w.reflect_resource<game::Progress>({ponko::field("best", &game::Progress::best), ponko::field("wins", &game::Progress::wins)});
    };
    ponko::game first("saves", 1, 1);
    first.data_dir(folder.c_str()).run_headless(0, [&](ponko::ctx& ctx) {
        reflect(ctx.world());
        CHECK(!ctx.storage_read_json<game::Progress>("progress.json"));   // a first run: no file
        CHECK(!ctx.world().try_resource<game::Progress>());
        ctx.world().set_resource(game::Progress{7, 2});
        ctx.storage_write_json<game::Progress>("progress.json");
    });
    ponko::game second("saves", 1, 1);
    auto w = second.data_dir(folder.c_str()).run_headless(0, [&](ponko::ctx& ctx) {
        reflect(ctx.world());
        CHECK(ctx.storage_read_json<game::Progress>("progress.json"));
        CHECK(ctx.storage_read_text("progress.json")->find("\"best\": 7") != std::string::npos);
        // At the start of a game a damaged file is kept aside, and the resource stays.
        using ponko::stored;
        CHECK(ctx.storage_load<game::Progress>("none.json") == stored::missing);
        CHECK(ctx.storage_load<game::Progress>("progress.json") == stored::loaded);
        const auto few = [](const game::Progress& p) { return p.best < 5; };
        CHECK(ctx.storage_load<game::Progress>("progress.json", few) == stored::recovered);
        CHECK(ctx.storage_read_text("progress.json.bad")->find("\"best\": 7") != std::string::npos);
        ctx.storage_write("progress.json", std::string("{\"best\": 1"));
        CHECK(ctx.storage_load<game::Progress>("progress.json") == stored::recovered);
        CHECK(ctx.resource<game::Progress>().best == 7 && *ctx.storage_read_text("progress.json.bad") == "{\"best\": 1");
        // A damaged file throws and leaves the loaded values.
        ctx.storage_write("progress.json", std::string("{\"best\": 1"));
        throws_kind([&] { ctx.storage_read_json<game::Progress>("progress.json"); }, PONKO_ERROR_JSON);
    });
    CHECK(w.resource<game::Progress>().best == 7 && w.resource<game::Progress>().wins == 2);
    std::filesystem::remove_all(dir);
}

namespace game { struct Tuning { float speed; std::uint32_t waves; }; }
static void data_files() {
    const auto file = std::filesystem::temp_directory_path() / "ponko-cpp-tuning.json";
    std::ofstream(file) << R"({"speed": 2.5, "waves": 3})";
    const std::string path = file.string();
    auto w = ponko::game("data", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto world = ctx.world();
        world.reflect_resource<game::Tuning>({ponko::field("speed", &game::Tuning::speed), ponko::field("waves", &game::Tuning::waves)});
        ctx.load_json<game::Tuning>(path.c_str());
        world.reflect<game::Tuning>({ponko::field("speed", &game::Tuning::speed), ponko::field("waves", &game::Tuning::waves)});
        const ponko::entity e = world.spawn(game::Tuning{0, 9});
        ctx.load_json<game::Tuning>(path.c_str(), e);
        CHECK(world.get<game::Tuning>(e).speed == 2.5f);

        // Lists: the file itself, or a field of it.
        const auto fields = {ponko::field("speed", &game::Tuning::speed), ponko::field("waves", &game::Tuning::waves)};
        const std::string lists = R"({"easy": {"waves": [{"speed": 1}, {"speed": 2.5, "waves": 3}]}, "prices": [1.5, 20], "none": []})";
        const auto waves = ponko::read_list<game::Tuning>(lists, fields, "easy.waves");
        CHECK(waves.size() == 2 && waves[0].speed == 1 && waves[0].waves == 0 && waves[1].speed == 2.5f && waves[1].waves == 3);
        CHECK((ponko::read_list<float>(lists, "prices") == std::vector<float>{1.5f, 20.0f}));
        CHECK(ponko::read_list<float>(lists, "none").empty());
        throws([&] { ponko::read_list<float>(lists, "hard"); });
        throws([&] { ponko::read_list<float>(lists, "easy"); });
        throws([&] { ponko::read_list<float>("[1, \"two\"]"); });
        throws([&] { ponko::read_list<float>("[1, "); });
        const auto list_file = std::filesystem::temp_directory_path() / "ponko-cpp-list.json";
        std::ofstream(list_file) << lists;
        CHECK(ctx.load_list<game::Tuning>(list_file.string().c_str(), fields, "easy.waves").size() == 2);
        CHECK(ctx.load_list<float>(list_file.string().c_str(), "prices")[1] == 20.0f);
        std::filesystem::remove(list_file);
        throws([&] { ctx.load_list<float>("no/such.json"); });
    });
    CHECK(w.resource<game::Tuning>().speed == 2.5f && w.resource<game::Tuning>().waves == 3);
    std::filesystem::remove(file);
}

namespace game { struct Armor { float rating; }; }
// A schema described from C++ is what the capabilities answer reports.
static void described_schemas_reach_capabilities() {
    ponko::game("described", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto world = ctx.world();
        world.reflect<game::Armor>("DescribedInCpp", {ponko::field("rating", &game::Armor::rating)});
        const auto before = ctx.capabilities_json();
        CHECK(before.find("\"DescribedInCpp\"") != std::string::npos);
        CHECK(before.find("\"MadeInCpp\"") == std::string::npos);
        world.describe_component("DescribedInCpp", R"({"Object":[["rating","Number"],["kind",{"Enum":["MadeInCpp"]}]]})");
        CHECK(ctx.capabilities_json().find("\"MadeInCpp\"") != std::string::npos);
        throws([&] { world.describe_component("NotReflected", R"("Number")"); });
    });
}

// Saved under the executable's assets/ copy (build output), so nothing to clean.
static void scenes_and_prefabs() {
    ponko::entity first = 0;
    std::vector<ponko::entity> palms;
    auto w = ponko::game("scenes", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto world = ctx.world();
        world.reflect<game::Health>({ponko::field("value", &game::Health::value)});
        // Sprites are saved by their image's name, and spawning loads it.
        auto model = world.spawn(ponko::transform_at({70, 80}), game::Health{9}, ponko::sprite_of(ctx.load_texture("crab.png"), ponko::colors::white, 4));
        ctx.save_prefab(model, "test-cpp-prefab.json");
        world.despawn(model);
        for (float x : {0.0f, 10.0f}) palms.push_back(ctx.spawn_prefab("test-cpp-prefab.json", {x, 100}));
        throws([&] { ctx.spawn_prefab("test-cpp-missing.json", {0, 0}); });
        throws([&] { ctx.load_scene("test-cpp-missing.json"); });
        throws([&] { ctx.save_prefab(model, "test-cpp-dead.json"); });
        first = palms[0];
        ctx.save_scene("test-cpp-scene.json");
    });
    CHECK(w.size() == 2);
    CHECK(w.get<ponko::transform2d>(palms[1]).position.x == 10 && w.get<game::Health>(palms[1]).value == 9);
    CHECK(w.get<ponko::sprite>(palms[1]).z == 4);
    auto loaded = ponko::game("scenes", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        ctx.world().reflect<game::Health>({ponko::field("value", &game::Health::value)});
        ctx.world().spawn(Tag{});   // replaced by the scene
        ctx.load_scene("test-cpp-scene.json");
    });
    CHECK(loaded.size() == 2 && loaded.get<game::Health>(first).value == 9);
    // A prefab with children: the root comes back, its parts are listed,
    // and despawning the root takes them too.
    ponko::game("scenes", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto cart = ctx.spawn_prefab("prefabs/cart.json", {50, 60});
        auto parts = ctx.prefab_parts(cart);
        CHECK(parts.size() == 4 && ctx.world().size() == 5);
        CHECK(ctx.world().get<ponko::transform2d>(cart).position.x == 50);
        for (auto part : parts) CHECK(ctx.prefab_parts(part).empty());   // parts aren't roots
        CHECK(ctx.despawn_prefab(cart) == 5 && ctx.world().size() == 0);
        // clear() despawns every entity at once; resources stay.
        ctx.spawn_prefab("prefabs/cart.json", {0, 0});
        ctx.world().set_resource(Tag{});
        ctx.world().clear();
        CHECK(ctx.world().size() == 0 && ctx.world().try_resource<Tag>());
    });
    // Offline, a lockstep load is a plain load; a failed one changes nothing.
    auto offline = ponko::game("scenes", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        ctx.world().reflect<game::Health>({ponko::field("value", &game::Health::value)});
        ctx.world().spawn(Tag{});
        ctx.load_scene("test-cpp-scene.json");
        throws([&] { ctx.load_scene("test-cpp-missing.json"); });
    });
    CHECK(offline.size() == 2 && offline.get<game::Health>(first).value == 9);
    // A level's look, and one shown without a level. The rest of a look is Rust's to test.
    ponko::game("scenes", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        ctx.world().reflect<game::Health>({ponko::field("value", &game::Health::value)});
        ctx.load_scene("test-cpp-scene.json", ponko::look_change::fade(1.0f));
        ctx.load_scene("test-cpp-scene.json", ponko::look_change::keep());
        CHECK(ctx.world().size() == 2);
        ctx.show_look(R"({"based_on": "look:evening", "light_2d": "#404040"})", 0.5f);
        ctx.show_look(ponko::look::night);
        throws([&] { ctx.show_look(R"({"fogg": {}})"); });
    });
}

static void project_file_test() {
    // A project of the engine's repository. It names no first level.
    ponko::game::from_project("coin_dash/project.json").run_headless(0, [&](ponko::ctx& ctx) {
        CHECK(ctx.window_size().x == 800.0f);
        bool threw = false;
        try { ctx.load_start_level(); } catch (const ponko::error&) { threw = true; }
        CHECK(threw);
    });
    bool threw = false;
    try { auto none = ponko::game::from_project("no/project.json"); } catch (const std::runtime_error&) { threw = true; }
    CHECK(threw);
}

// A mod pack as `ponko pack` writes it (version 1, files stored as they are).
static std::vector<std::uint8_t> mod_pack(std::vector<std::pair<std::string, std::string>> files) {
    std::sort(files.begin(), files.end());
    auto crc32 = [](const std::string& s) {
        std::uint32_t c = 0xffffffffu;
        for (unsigned char b : s) { c ^= b; for (int k = 0; k < 8; ++k) c = (c >> 1) ^ (0xedb88320u & (0u - (c & 1u))); }
        return ~c;
    };
    std::vector<std::uint8_t> index, data, out;
    auto put = [](std::vector<std::uint8_t>& v, std::uint64_t x, int bytes) { for (int i = 0; i < bytes; ++i) v.push_back(std::uint8_t(x >> (8 * i))); };
    for (const auto& [name, bytes] : files) {
        put(index, name.size(), 2);
        index.insert(index.end(), name.begin(), name.end());
        index.push_back(0);
        put(index, data.size(), 8);
        put(index, bytes.size(), 8);
        put(index, bytes.size(), 8);
        put(index, crc32(bytes), 4);
        data.insert(data.end(), bytes.begin(), bytes.end());
    }
    for (char c : std::string("PONKOPAK")) out.push_back(std::uint8_t(c));
    put(out, 1, 4);
    put(out, files.size(), 4);
    put(out, index.size(), 8);
    put(out, data.size(), 8);
    out.insert(out.end(), index.begin(), index.end());
    out.insert(out.end(), data.begin(), data.end());
    return out;
}

static void mods() {
    const auto dir = std::filesystem::temp_directory_path();
    auto write = [&](const char* name, const std::vector<std::uint8_t>& bytes) {
        std::ofstream(dir / name, std::ios::binary).write(reinterpret_cast<const char*>(bytes.data()), std::streamsize(bytes.size()));
        return (dir / name).string();
    };
    auto manifest = [](const char* id, const char* requires) {
        return std::string(R"({"format":"ponko-mod","version":1,"id":")") + id + R"(","requires":[)" + requires + "]}";
    };
    const std::string health = R"({"format":"ponko-prefab","version":1,"components":{"game::Health":{"value":)";
    const auto base = write("ponko-cpp-mod-base.pack", mod_pack({{"mod.json", manifest("base", "")}, {"prefabs/bat.json", health + "3}}}"}}));
    const auto strong = write("ponko-cpp-mod-strong.pack", mod_pack({{"mod.json", manifest("strong", R"("base")")}, {"prefabs/bat.json", health + "30}}}"}, {"prefabs/rat.json", health + "5}}}"}}));
    const auto ghost = write("ponko-cpp-mod-ghost.pack", mod_pack({{"mod.json", manifest("ghost", "")}, {"prefabs/ghost.json", R"({"format":"ponko-prefab","version":1,"components":{"Ghost":{}}})"}}));
    ponko::game("mods", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        ctx.world().reflect<game::Health>({ponko::field("value", &game::Health::value)});
        CHECK(ctx.mod_ids().empty() && ctx.mods_fingerprint() == 0);
        // A component the game doesn't reflect: the whole set is refused, naming the mod and file.
        bool refused = false;
        try { ctx.mount_mods({base, ghost}); } catch (const ponko::error& e) {
            refused = e.kind() == PONKO_ERROR_NOT_FOUND && e.path() == "prefabs/ghost.json" && std::string(e.what()).find("mod \"ghost\"") != std::string::npos;
        }
        CHECK(refused && ctx.mod_ids().empty());
        // "strong" requires "base", so "base" loads first; "strong"'s bat wins.
        ctx.mount_mods({strong, base});
        CHECK((ctx.mod_ids() == std::vector<std::string>{"base", "strong"}));
        CHECK(ctx.mod_provider("prefabs/bat.json") == std::optional<std::string>("strong"));
        CHECK(!ctx.mod_provider("crab.png"));
        CHECK((ctx.mod_files_under("prefabs/") == std::vector<std::string>{"prefabs/bat.json", "prefabs/rat.json"}));
        CHECK(ctx.mods_fingerprint() != 0);
        auto bat = ctx.spawn_prefab("prefabs/bat.json", {0, 0});
        CHECK(ctx.world().get<game::Health>(bat).value == 30);
        throws([&] { ctx.mount_mods({base}); });   // once per game
    });
    // The same packs from memory: a refused set names the mod and file, a good one mounts.
    ponko::game("mods from memory", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        ctx.world().reflect<game::Health>({ponko::field("value", &game::Health::value)});
        const auto in_memory = [](const char* name, std::vector<std::uint8_t> bytes) { return ponko::ctx::mod_bytes{name, std::move(bytes)}; };
        bool refused = false;
        try {
            ctx.mount_mods_from_memory({in_memory("ghost.pack", mod_pack({{"mod.json", manifest("ghost", "")}, {"prefabs/ghost.json", R"({"format":"ponko-prefab","version":1,"components":{"Ghost":{}}})"}}))});
        } catch (const ponko::error& e) {
            refused = e.kind() == PONKO_ERROR_NOT_FOUND && e.path() == "prefabs/ghost.json";
        }
        CHECK(refused && ctx.mod_ids().empty());
        ctx.mount_mods_from_memory({
            in_memory("strong.pack", mod_pack({{"mod.json", manifest("strong", R"("base")")}, {"prefabs/bat.json", health + "30}}}"}})),
            in_memory("base.pack", mod_pack({{"mod.json", manifest("base", "")}, {"prefabs/bat.json", health + "3}}}"}})),
        });
        CHECK((ctx.mod_ids() == std::vector<std::string>{"base", "strong"}));
        CHECK(ctx.world().get<game::Health>(ctx.spawn_prefab("prefabs/bat.json", {0, 0})).value == 30);
    });
}

// Code mods from C++ (CMake option PONKO_MODS_WASM: the library was built with `--features mods-wasm`):
// a mod function called by name with numbers, the fuel limit, and host functions that reach only what the
// game exposed. Without the feature every call throws "unsupported".
static void code_mods() {
    // add(i32, i32) -> i32, half(f64) -> f64, spin() (loops forever), turn(entity, radians) -> i32
    // (set_field "Transform2D.rotation"), spawn(x, y) -> i64 (spawn_prefab "prefabs/bat.json"), random() -> f32;
    // crates/ponko_ffi/tests/mod_code.rs has the same module.
    static const unsigned char module_bytes[] = {
        0, 97, 115, 109, 1, 0, 0, 0, 1, 47, 8, 96, 4, 126, 127, 127, 124, 1, 127, 96, 4, 127, 127, 125, 125, 1, 126,
        96, 0, 1, 125, 96, 2, 127, 127, 1, 127, 96, 1, 124, 1, 124, 96, 0, 0, 96, 2, 126, 124, 1, 127, 96, 2, 125,
        125, 1, 126, 2, 55, 3, 5, 112, 111, 110, 107, 111, 9, 115, 101, 116, 95, 102, 105, 101, 108, 100, 0, 0, 5,
        112, 111, 110, 107, 111, 12, 115, 112, 97, 119, 110, 95, 112, 114, 101, 102, 97, 98, 0, 1, 5, 112, 111, 110,
        107, 111, 6, 114, 97, 110, 100, 111, 109, 0, 2, 3, 7, 6, 3, 4, 5, 6, 7, 2, 5, 3, 1, 0, 1, 7, 54, 7, 6, 109,
        101, 109, 111, 114, 121, 2, 0, 3, 97, 100, 100, 0, 3, 4, 104, 97, 108, 102, 0, 4, 4, 115, 112, 105, 110, 0, 5,
        4, 116, 117, 114, 110, 0, 6, 5, 115, 112, 97, 119, 110, 0, 7, 6, 114, 97, 110, 100, 111, 109, 0, 8, 10, 63, 6,
        7, 0, 32, 0, 32, 1, 106, 11, 14, 0, 32, 0, 68, 0, 0, 0, 0, 0, 0, 224, 63, 162, 11, 7, 0, 3, 64, 12, 0, 11, 11,
        12, 0, 32, 0, 65, 0, 65, 20, 32, 1, 16, 0, 11, 12, 0, 65, 32, 65, 16, 32, 0, 32, 1, 16, 1, 11, 4, 0, 16, 2,
        11, 11, 47, 2, 0, 65, 0, 11, 20, 84, 114, 97, 110, 115, 102, 111, 114, 109, 50, 68, 46, 114, 111, 116, 97,
        116, 105, 111, 110, 0, 65, 32, 11, 16, 112, 114, 101, 102, 97, 98, 115, 47, 98, 97, 116, 46, 106, 115, 111,
        110, 0, 36, 4, 110, 97, 109, 101, 1, 21, 3, 0, 3, 115, 101, 116, 1, 5, 115, 112, 97, 119, 110, 2, 6, 114, 97,
        110, 100, 111, 109, 3, 6, 1, 5, 1, 0, 1, 108
    };
    const std::string code(reinterpret_cast<const char*>(module_bytes), sizeof module_bytes);
    const std::string bat = R"({"format":"ponko-prefab","version":1,"components":{"Transform2D":{"position":[0.0,0.0],"rotation":0.0,"scale":[1.0,1.0]}}})";
    const auto crawler = mod_pack({{"mod.json", R"({"format":"ponko-mod","version":1,"id":"crawler","code":"code.wasm"})"}, {"code.wasm", code}, {"prefabs/bat.json", bat}});
    ponko::game("code mods", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
#ifdef PONKO_MODS_WASM
        throws_kind([&] { ctx.mod_function("crawler", "add"); }, PONKO_ERROR_NOT_FOUND); // nothing mounted yet
        ctx.mount_mods_from_memory({ponko::ctx::mod_bytes{"crawler.pack", crawler}});
        const auto add = ctx.mod_function("crawler", "add");
        const auto sum = ctx.call_mod(add, {ponko::mod_i32(40), ponko::mod_i32(2)});
        CHECK(sum && sum->kind == PONKO_MOD_I32 && sum->i == 42);
        const auto half = ctx.call_mod(ctx.mod_function("crawler", "half"), {ponko::mod_f64(5)});
        CHECK(half && half->f == 2.5);
        throws_kind([&] { ctx.mod_function("crawler", "fly"); }, PONKO_ERROR_NOT_FOUND);
        // Out of fuel: an error naming the mod, and the mod stays callable.
        bool stopped = false;
        try { ctx.call_mod(ctx.mod_function("crawler", "spin")); } catch (const ponko::error& e) {
            stopped = std::string(e.what()).find("fuel") != std::string::npos && std::string(e.what()).find("crawler") != std::string::npos;
        }
        CHECK(stopped);
        CHECK(ctx.call_mod(add, {ponko::mod_i32(1), ponko::mod_i32(1)})->i == 2);
        // set_field reaches only an exposed entity.
        auto e = ctx.world().spawn(ponko::transform_at({0, 0}));
        const auto turn = ctx.mod_function("crawler", "turn");
        CHECK(ctx.call_mod(turn, {ponko::mod_i64(std::int64_t(e)), ponko::mod_f64(0.5)})->i == -1);
        ctx.mod_expose(e);
        CHECK(ctx.call_mod(turn, {ponko::mod_i64(std::int64_t(e)), ponko::mod_f64(0.5)})->i == 0);
        CHECK(ctx.world().get<ponko::transform2d>(e).rotation == 0.5f);
        CHECK(ctx.mod_hide(e) && !ctx.mod_hide(e));
        CHECK(ctx.call_mod(turn, {ponko::mod_i64(std::int64_t(e)), ponko::mod_f64(1)})->i == -1);
        // spawn_prefab reaches only an exposed prefab.
        const auto spawn = ctx.mod_function("crawler", "spawn");
        CHECK(ctx.call_mod(spawn, {ponko::mod_f32(3), ponko::mod_f32(4)})->i == -1);
        ctx.mod_expose_prefab("prefabs/bat.json");
        const auto spawned = ctx.call_mod(spawn, {ponko::mod_f32(3), ponko::mod_f32(4)})->i;
        CHECK(spawned >= 0 && ctx.world().get<ponko::transform2d>(ponko::entity(spawned)).position.x == 3.0f);
        // random: same seed, same sequence.
        const auto random = ctx.mod_function("crawler", "random");
        ctx.mod_seed_random(5);
        const double first = ctx.call_mod(random)->f;
        ctx.mod_seed_random(5);
        CHECK(ctx.call_mod(random)->f == first && first >= 0 && first < 1);
#else
        throws_kind([&] { ctx.mod_function("crawler", "add"); }, PONKO_ERROR_UNSUPPORTED);
        throws_kind([&] { ctx.mod_seed_random(1); }, PONKO_ERROR_UNSUPPORTED);
        throws([&] { ctx.mount_mods_from_memory({ponko::ctx::mod_bytes{"crawler.pack", crawler}}); });
#endif
    });
}

static void three_d() {
    auto probes = ponko::game("probes", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        auto e = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}), ponko::reflection_probe3d_default());
        ctx.bake_reflection_probe(e);
        auto p = ctx.world().get<ponko::reflection_probe3d>(e);
        CHECK(p.content == 1 && p.box_projection);
        ctx.bake_reflection_probe(e);
        CHECK(ctx.world().get<ponko::reflection_probe3d>(e).content == 1);
    });
    CHECK(probes.size() == 1);
    auto decals = ponko::game("decals", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        std::vector<std::uint8_t> pixels(2 * 2 * 4, 255);
        auto colors = ctx.create_texture_array(2, 2, pixels, ponko::texture_kind::color);
        throws([&] { ctx.set_decal_textures(colors); }); // decals want TextureKind::Data arrays
        auto images = ctx.create_texture_array(2, 2, pixels, ponko::texture_kind::data);
        ctx.set_decal_textures(images);
        CHECK(!ctx.supports_decals()); // no GPU in a headless run
        auto mark = ponko::decal3d_default();
        mark.size = {2, 2, 1};
        mark.order = 3;
        mark.normal_image = ponko::decal_no_image;
        auto e = ctx.world().spawn(ponko::transform3d_at({0, 1, 0}), mark, ponko::receives_decals{0});
        CHECK(ctx.world().get<ponko::decal3d>(e).order == 3 && ctx.world().get<ponko::decal3d>(e).size.x == 2);
        CHECK(ctx.world().get<ponko::receives_decals>(e).layers == 0);
        // Only its shadow: no camera draws it; off again shows it.
        CHECK(!ctx.world().shadow_only(e));
        ctx.world().set_shadow_only(e, true);
        CHECK(ctx.world().shadow_only(e));
        ctx.world().set_shadow_only(e, false);
        CHECK(!ctx.world().shadow_only(e));
        ctx.world().set_smooth_motion(e);
        CHECK(ctx.world().smooth_motion(e));
        ctx.world().set_smooth_motion(e, false);
        CHECK(!ctx.world().smooth_motion(e));
        ctx.clear_decal_textures();
    });
    CHECK(decals.size() == 1);
    {
        // Far cells and clustered meshes: plain CPU work, no game needed.
        auto sphere = ponko::mesh_data::sphere(5, 16);
        auto far = sphere.clustered(3);
        CHECK(far.view().index_count > 0 && far.view().index_count < sphere.view().index_count);
        throws([&] { (void)sphere.clustered(0); });
        ponko::far_cell cell({100, 0, 0});
        std::vector<std::array<float, 16>> street;
        for (int i = 0; i < 10; ++i) street.push_back({1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, float(i) * 15, 5, 0, 1});
        cell.add(sphere, ponko::colors::white, street);
        throws([&] { cell.add(sphere, ponko::colors::white, street, {ponko::colors::white}); });
        CHECK(cell.copies() == 10 && cell.triangles() == 10 * sphere.view().index_count / 3);
        CHECK(cell.center().x == 100 && cell.radius() > 100);
        CHECK(cell.switch_distance(2000) == 2000 - cell.radius());
        auto merged = cell.build(ponko::far_cell::pixel_size(3000, 0.1f, 128));
        CHECK(merged.view().index_count / 3 < cell.triangles());
        throws([&] { (void)cell.build(-1); });
    }
    ponko::world lights;
    auto lamp = lights.spawn(ponko::transform3d_at({1, 2, 3}), ponko::point_light3d{ponko::colors::red, 20, 12, false, 0});
    auto beam = lights.spawn(ponko::transform3d_at({0, 3, 0}), ponko::spot_light3d{ponko::colors::white, 40, 25, .2f, .5f, true, 256});
    CHECK(lights.get<ponko::point_light3d>(lamp).range == 12);
    CHECK(lights.get<ponko::spot_light3d>(beam).inner_angle == .2f);
    CHECK(lights.get<ponko::spot_light3d>(beam).shadows);
    CHECK(lights.get<ponko::spot_light3d>(beam).shadow_resolution == 256);
    CHECK(lights.get<ponko::point_light3d>(lamp).shadow_resolution == 0);
    lights.each([](ponko::point_light3d& p) { p.intensity += 1; });
    CHECK(lights.get<ponko::point_light3d>(lamp).intensity == 21);
    std::vector<ponko::entity> cubes;
    ponko::mesh cube{};
    auto spin = [](ponko::ctx& ctx) {
        ctx.world().each([](ponko::transform3d& t, const ponko::model&) { t.rotation = ponko::quat_from_rotation_y(0.1f) * t.rotation; });
    };
    auto w = ponko::game("3d", 640, 480).sim_system(spin, "spin").run_headless(5, [&](ponko::ctx& ctx) {
        auto stone = ctx.create_material(ponko::material_of(ponko::rgb(.5f, .5f, .5f)));
        cube = ctx.create_mesh(ponko::mesh_data::cube(1), stone);
        for (int i = 0; i < 3; ++i)
            cubes.push_back(ctx.world().spawn(ponko::transform3d_at({float(i) * 2, 0, 0}), ponko::model_of(cube, ponko::colors::red)));
        throws([&] { ctx.create_mesh(ponko::mesh_data::cube(1), ponko::material{99}); });
        auto shiny = ponko::material_of(ponko::colors::white);
        shiny.metallic = 2;
        throws([&] { ctx.create_material(shiny); });
        throws([] { ponko::mesh_data({{0, 0, 0}, {1, 0, 0}, {0, 1, 0}}, {0, 1}); });
        auto tile = ctx.create_terrain_tile(std::vector<float>(81, 0.0f), 16, stone);
        CHECK(tile.lod_distance == 16 && tile.lods[0].id != tile.lods[3].id);
        ctx.world().spawn(ponko::transform3d_at({0, 0, 0}), tile);
        throws([&] { ctx.create_terrain_tile(std::vector<float>(80, 0.0f), 16, stone); });
        const std::vector<ponko::vec3> path{{1, 0, 1}, {1, 0, 3}};
        const std::vector<ponko::vec2> profile{{-0.5f, 0}, {0.5f, 0}};
        ponko::sweep_options sweep;
        CHECK(sweep.struct_size == sizeof(PonkoSweepOptions) && sweep.version == PONKO_SWEEP_OPTIONS_VERSION);
        ponko::heightfield slope({0, 4, 0, 4}, 4);
        sweep.height_user = &slope;
        sweep.height = [](float x, float z, void* ground) {
            return static_cast<const ponko::heightfield*>(ground)->height_at(x, z).value_or(std::numeric_limits<float>::quiet_NaN());
        };
        sweep.height_offset = 0.25f;
        const auto road = ponko::mesh_data::sweep(path, profile, sweep);
        const auto road_view = road.view();
        CHECK(road_view.vertex_count == 4 && road_view.positions[0].y == 0.75f);
        throws([&] { ponko::mesh_data::sweep({}, profile); });
        auto newer = sweep;
        newer.version = PONKO_SWEEP_OPTIONS_VERSION + 1;
        throws([&] { ponko::mesh_data::sweep(path, profile, newer); });
        throws([] { ponko::mesh_data::heightfield({0, 0, 0}, 1); });
        auto layers = ctx.create_texture_array(1, 1, std::vector<std::uint8_t>(8, 200), ponko::texture_kind::color);
        CHECK(layers.layers == 2);
        auto weights = ctx.create_texture_array(1, 1, std::vector<std::uint8_t>(4, 255), ponko::texture_kind::data);
        auto ground = ctx.create_terrain_material(ponko::terrain_material_of(layers, weights, {0, 0}, {16, 16}));
        CHECK(ground.id != stone.id);
        throws([&] { ctx.create_texture_array(1, 1, std::vector<std::uint8_t>(6, 0), ponko::texture_kind::color); });
        throws([&] { ctx.create_terrain_material(ponko::terrain_material_of(layers, weights, {0, 0}, {0, 0})); });
        auto grey = ctx.create_effect("grey", "fn effect(p: Pixel) -> vec3<f32> { return vec3<f32>(p.color.g); }");
        ctx.set_effects({ponko::screen_effect_of(grey), ponko::screen_effect_of(grey, stone)});
        CHECK(ctx.effects().size() == 2 && ctx.effects()[1].material.id == stone.id);
        throws([&] { ctx.create_effect("bad", "fn effect(p: Pixel) -> f32 { return 1.0; }"); });
        {
            auto shaders = ctx.shader_status();
            CHECK(shaders.size() >= 2);
            auto& grey_status = shaders[shaders.size() - 2];
            CHECK(grey_status.shader == "grey" && grey_status.ok() && grey_status.errors.empty());
            CHECK(grey_status.info.kind == PONKO_SHADER_EFFECT && grey_status.info.outcome == PONKO_SHADER_COMPILED);
            auto& bad = shaders.back();
            CHECK(bad.shader == "bad" && !bad.ok() && bad.info.outcome == PONKO_SHADER_FAILED);
            CHECK(bad.info.diagnostics == 1 && bad.info.line > 0 && bad.errors.rfind("bad", 0) == 0);
            CHECK(ctx.shader_status_json().find("\"outcome\":\"failed\"") != std::string::npos);
        }
        throws([&] { ctx.set_effects({ponko::screen_effect_of(ponko::effect{99})}); });
        ctx.set_effects({});
        CHECK(ctx.effects().empty());
        auto mirror = ctx.create_render_target(32, 16);
        CHECK(mirror.width == 32 && mirror.height == 16);
        auto eye = ctx.camera3d();
        eye.position = {0, 5, 0};
        auto below = ctx.reflection_camera(eye, mirror, 1);
        CHECK(below.camera.position.y == -3 && below.has_clip_plane && below.clip_plane[3] == -1);
        ctx.set_target_cameras({below, ponko::target_camera_of(eye, mirror)});
        CHECK(ctx.target_cameras().size() == 2 && !ctx.target_cameras()[1].has_clip_plane);
        const std::uint8_t px[4] = {255, 255, 255, 255};
        auto plain = ctx.create_texture(1, 1, px, sizeof px);
        // A texture is not a render target: the typed helpers don't compile
        // with one, and a C struct holding one is refused at run time.
        static_assert(!std::is_convertible<ponko::texture, ponko::render_target>::value, "a texture is not a render target");
        static_assert(std::is_convertible<ponko::render_target, ponko::texture>::value, "a render target is read as a texture");
        static_assert(sizeof(ponko::render_target) == sizeof(ponko::texture), "same layout");
        ponko::target_camera raw{eye, plain, false, {0, 0, 0, 0}};
        throws([&] { ctx.set_target_cameras({raw}); });
        throws([&] { (void)ctx.render_target_of(plain); });
        CHECK(ctx.render_target_of(mirror).id == mirror.id && ctx.render_target_of(mirror).width == 32);
        CHECK(mirror.texture().id == mirror.id && ctx.is_live(mirror) && ctx.is_live(mirror.texture()));
        throws([&] { ctx.create_render_target(0, 4); });
        ctx.set_target_cameras({});
        auto batch_material = ctx.create_material(ponko::material_of(ponko::colors::white));
        auto batch_mesh = ctx.create_mesh(ponko::mesh_data::cube(1.0f), batch_material);
        std::vector<std::array<float,16>> batch_matrices = {{{1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1}}};
        auto batch = ctx.create_instance_batch(batch_mesh,batch_matrices);
        ctx.update_instance_batch(batch,batch_matrices);
        for (std::uint32_t mode=0; mode<3; ++mode) ctx.set_instance_batch_culling(batch,mode);
        throws([&] {ctx.set_instance_batch_culling(batch,3);});
        auto cells_batch = ctx.create_instance_batch(batch_mesh,{});
        auto cell = ctx.add_instance_cell(cells_batch,batch_matrices);
        auto other_cell = ctx.add_instance_cell(cells_batch,batch_matrices);
        CHECK(ctx.instance_cell_len(cell)==1);
        ctx.replace_instance_cell(cell,{batch_matrices[0],batch_matrices[0]});
        // Replacing one cell leaves the others.
        CHECK(ctx.instance_cell_len(cell)==2 && ctx.instance_cell_len(other_cell)==1);
        throws([&] {ctx.add_instance_cell(cells_batch,batch_matrices,{ponko::colors::white,ponko::colors::white});});
        ctx.free_instance_cell(cell);
        ctx.free_instance_cell(cell);
        throws([&] {ctx.instance_cell_len(cell);});
        throws([&] {ctx.replace_instance_cell(cell,batch_matrices);});
        ctx.free_instance_batch(cells_batch);
        throws([&] {ctx.instance_cell_len(other_cell);});
        throws([&] {ctx.add_instance_cell(cells_batch,batch_matrices);});
        ctx.free_instance_batch(batch);
        throws([&] {ctx.set_instance_batch_culling(batch,0);});
        throws([&] {ctx.update_instance_batch(batch,batch_matrices);});
        auto buffer = ctx.create_gpu_buffer(65);
        ctx.write_gpu_buffer(buffer, 64, {{1, 2, 3, 4}});
        throws([&] { ctx.write_gpu_buffer(buffer, 65, {{1, 2, 3, 4}}); });
        auto spare = ctx.create_gpu_buffer(2);
        ctx.free_gpu_buffer(spare);
        throws([&] { ctx.free_gpu_buffer(spare); });
        throws([&] { ctx.write_gpu_buffer(spare, 0, {{1, 2, 3, 4}}); });
        ctx.set_gpu_buffer_motion(buffer, true);
        throws([&] { ctx.set_gpu_buffer_motion(spare, true); });
        auto reused = ctx.create_gpu_buffer(3);  // the freed slot comes back under a new id
        CHECK((reused.id & 0x000FFFFFu) == (spare.id & 0x000FFFFFu) && reused.id != spare.id);  // same 20-bit slot
        throws([&] { ctx.write_gpu_buffer(spare, 0, {{1, 2, 3, 4}}); });
        // Reads back on the CPU: never answered on the frame they were asked for.
        std::vector<std::array<float, 4>> read_values;
        auto read = ctx.read_gpu_buffer(buffer, 60, 65);
        CHECK(!ctx.readback(read, read_values) && read_values.empty());
        throws([&] { ctx.read_gpu_buffer(buffer, 64, 66); });
        throws([&] { ctx.read_gpu_buffer(buffer, 3, 3); });
        throws([&] { ctx.read_gpu_buffer(spare, 0, 1); });
        auto texels = ctx.read_render_target(mirror, 0, 0, 2, 2);
        CHECK(!ctx.readback(texels, read_values));
        throws([&] { ctx.read_render_target(mirror, 0, 0, 0, 1); });
        auto update = ctx.create_compute("update", "fn update(i: u32) { items[i].x += frame.time.y; }");
        ctx.set_compute_passes({ponko::buffer_compute_pass(update, buffer)});
        CHECK(ctx.compute_passes()[0].has_buffer && ctx.compute_passes()[0].buffer.id == buffer.id);
        auto fade = ctx.create_compute("fade", "fn compute(c: Cell) -> vec4<f32> { return c.value * 0.9; }");
        ctx.set_compute_passes({ponko::compute_pass_of(fade, mirror), ponko::compute_pass_of(fade, mirror, stone)});
        CHECK(ctx.compute_passes().size() == 2 && ctx.compute_passes()[1].material.id == stone.id);
        throws([&] { ctx.create_compute("bad", "fn compute(c: Cell) -> f32 { return 1.0; }"); });
        ponko::compute_pass raw_pass{false, {}, fade, plain, false, {}};  // a texture: refused at run time
        throws([&] { ctx.set_compute_passes({raw_pass}); });
        throws([&] { ctx.set_compute_passes({ponko::compute_pass_of(ponko::compute{9}, mirror)}); });
        ctx.set_compute_passes({});

        auto cam = ctx.camera3d();
        cam.position = {0, 5, 10};
        ctx.set_camera3d(cam);
        ctx.camera3d_look_at({0, 0, 0});
        CHECK(!ctx.occlusion_culling());
        ctx.set_occlusion_culling(true);
        CHECK(ctx.occlusion_culling());
        ctx.set_occlusion_culling(false);
        CHECK(ponko::forward(ponko::looking_at(ponko::transform3d_at(cam.position), {0, 0, 0})).z < 0);
        cam.near_plane = 0;
        throws([&] { ctx.set_camera3d(cam); });
        auto light = ctx.lighting();
        CHECK(light.shadows && light.shadow_cascades == 4);
        light.sun_direction = {-1, -1, 0};
        light.shadow_cascades = 2;
        CHECK(!light.has_equator);
        light.has_equator = true;
        light.equator_color = ponko::rgb(0, 1, 0);
        ctx.set_lighting(light);
        CHECK(ctx.lighting().shadow_cascades == 2);
        CHECK(ctx.lighting().has_equator && ctx.lighting().equator_color.g == 1);
        light.has_equator = false;
        ctx.set_lighting(light);
        CHECK(!ctx.lighting().has_equator);
        {
            auto bounced = light;
            CHECK(bounced.gi_enabled && bounced.gi_extent.x == 32 && bounced.gi_reach == 48);
            bounced.gi_spacing = 0;
            throws([&] { ctx.set_lighting(bounced); });
            bounced.gi_spacing = 1.5f;
            bounced.gi_reach = 60;
            bounced.gi_sky_indoors = 2;
            throws([&] { ctx.set_lighting(bounced); });
            bounced.gi_sky_indoors = 0.5f;
            ctx.set_lighting(bounced);
            CHECK(ctx.lighting().gi_enabled && ctx.lighting().gi_spacing == 1.5f && ctx.lighting().gi_reach == 60 &&
                  ctx.lighting().gi_sky_indoors == 0.5f);
            ctx.set_lighting(light);
        }
        light.shadow_cascades = 0;
        throws([&] { ctx.set_lighting(light); });
        auto sky = ctx.sky();
        CHECK(sky.atmosphere && sky.fog_density == 0);
        sky.fog_density = 0.01f;
        ctx.set_sky(sky);
        CHECK(ctx.sky().fog_density == 0.01f);
        CHECK(sky.fog_end == 0 && sky.fog_sun_focus == 0.7f);
        sky.fog_start = 500;
        sky.fog_end = 1200;
        ctx.set_sky(sky);
        CHECK(ctx.sky().fog_end == 1200);
        sky.fog_sun_focus = 1;
        throws([&] { ctx.set_sky(sky); });
        sky.fog_sun_focus = 0.7f;
        sky.light_shafts = 2;
        throws([&] { ctx.set_sky(sky); });
        sky.light_shafts = 1;
        ctx.set_sky(sky);
        CHECK(ctx.sky().light_shafts == 1);
        CHECK(ctx.light_shaft_mode() == ponko::light_shaft_mode::in_material);
        ctx.set_light_shaft_mode(ponko::light_shaft_mode::quarter);
        CHECK(ctx.light_shaft_mode() == ponko::light_shaft_mode::quarter);
        throws([&] { ctx.set_light_shaft_mode(static_cast<ponko::light_shaft_mode>(7)); });
        CHECK(ctx.light_shaft_mode() == ponko::light_shaft_mode::quarter);
        ctx.set_light_shaft_mode(ponko::light_shaft_mode::in_material);
        sky.light_shafts = 0;
        sky.sun_size_degrees = 0;
        throws([&] { ctx.set_sky(sky); });
        CHECK(ponko::sun_direction_at(12).y < -0.8f);
        auto post = ctx.post();
        CHECK(post.tonemap == uint32_t(ponko::tonemap::aces) && post.contrast == 1 && !post.has_lut);
        post.tonemap = uint32_t(ponko::tonemap::neutral);
        post.bloom = 0.2f;
        CHECK(post.anti_aliasing == 0 && post.ao_enabled && post.ao_radius == 1);
        post.anti_aliasing = uint32_t(ponko::anti_aliasing::smaa);
        post.ao_enabled = true; post.ao_half_resolution = true; post.ao_temporal = true; post.ao_radius = 2; post.ao_intensity = 1.5f;
        post.ao_slices = 4; post.ao_steps = 8;
        ctx.set_post(post);
        CHECK(ctx.post().tonemap == uint32_t(ponko::tonemap::neutral));
        CHECK(ctx.post().ao_half_resolution && ctx.post().ao_temporal && ctx.post().ao_enabled && ctx.post().ao_radius == 2 && ctx.post().ao_steps == 8);
        CHECK(ctx.post().anti_aliasing == uint32_t(ponko::anti_aliasing::smaa));
        auto invalid_post = post; invalid_post.anti_aliasing = 4;
        throws([&] { ctx.set_post(invalid_post); });
        invalid_post = post; invalid_post.taa_sharpness = 2;
        throws([&] { ctx.set_post(invalid_post); });
        invalid_post = post; invalid_post.contact_shadows = -1;
        throws([&] { ctx.set_post(invalid_post); });
        invalid_post = post; invalid_post.ssr = 1.5f;
        throws([&] { ctx.set_post(invalid_post); });
        invalid_post = post; invalid_post.ssr_max_distance = -1;
        throws([&] { ctx.set_post(invalid_post); });
        {
            auto reflective = post;
            reflective.ssr = 0.7f;
            reflective.ssr_max_distance = 15;
            ctx.set_post(reflective);
            CHECK(ctx.post().ssr == 0.7f && ctx.post().ssr_max_distance == 15);
            ctx.set_post(post);
        }
        {
            auto temporal = post;
            temporal.anti_aliasing = uint32_t(ponko::anti_aliasing::taa);
            temporal.taa_sharpness = 0.5f;
            temporal.ao_enabled = true;
            temporal.ao_temporal = true;
            ctx.set_post(temporal);
            ctx.reset_temporal_history();
            auto mover = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
            ctx.reset_motion(mover);
            ctx.world().despawn(mover);
            throws_invalid([&] { ctx.reset_motion(mover); }, "no such entity");
            CHECK(ctx.post().anti_aliasing == 3 && ctx.post().taa_sharpness == 0.5f);
            ctx.set_post(post);
        }
        invalid_post = post; invalid_post.ao_radius = 0;
        throws([&] { ctx.set_post(invalid_post); });
        post.saturation = -1;
        throws([&] { ctx.set_post(post); });

        // Graphics quality presets, switched at run time.
        CHECK(ctx.post().render_scale == 1 && ctx.post().sharpen == 0);
        auto quality = ponko::graphics_quality_preset(ponko::quality_level::medium);
        CHECK(ponko::graphics_quality_level(quality) == ponko::quality_level::medium);
        CHECK(quality.shadow_cascades == 3 && quality.anti_aliasing == uint32_t(ponko::anti_aliasing::fxaa));
        ctx.set_graphics_quality(quality);
        CHECK(ctx.lighting().shadow_cascades == 3 && ctx.lighting().shadow_resolution == 2048);
        CHECK(ctx.graphics_quality().light_shadow_views == 4);
        CHECK(ctx.lighting().light_shadow_atlas == 2048);
        quality = ponko::graphics_quality_preset(ponko::quality_level::low);
        ctx.set_graphics_quality(quality);
        CHECK(ctx.post().render_scale < 1 && ctx.lighting().light_shadow_views == 0);
        quality.shadow_cascades = 3;
        CHECK(ponko::graphics_quality_level(quality) == ponko::quality_level::custom);
        auto bad_quality = quality; bad_quality.render_scale = 4;
        throws([&] { ctx.set_graphics_quality(bad_quality); });
        throws([&] { ponko::graphics_quality_preset(ponko::quality_level::custom); });
        CHECK(ctx.graphics_quality().shadow_cascades == 2);
        // GPU tiers: no GPU headless; tier reports and presets need none.
        CHECK(!ctx.gpu_capabilities() && !ctx.gpu_tier() && !ctx.recommended_graphics_quality());
        CHECK(!ctx.gpu_has(ponko::gpu_feature::compute));
        CHECK(ponko::gpu_tier_report(ponko::gpu_tier::desktop).find("\"tier\":\"desktop\"") != std::string::npos);
        CHECK(!ponko::gpu_tier_has(ponko::gpu_tier::webgl2, ponko::gpu_feature::screen_space_reflections));
        CHECK(ponko::gpu_tier_has(ponko::gpu_tier::baseline, ponko::gpu_feature::compute_culling));
        CHECK(!ponko::gpu_tier_has(ponko::gpu_tier::baseline, ponko::gpu_feature::gpu_skinning));
        CHECK(ponko::gpu_tier_has(ponko::gpu_tier::desktop, ponko::gpu_feature::frame_generation));
        throws([&] { ponko::gpu_tier_has(ponko::gpu_tier::desktop, ponko::gpu_feature(14)); });
        CHECK(ponko::graphics_quality_level(ponko::graphics_quality_for_tier(ponko::gpu_tier::baseline)) == ponko::quality_level::low);
        CHECK(ponko::graphics_quality_for_tier(ponko::gpu_tier::webgl2).anti_aliasing == uint32_t(ponko::anti_aliasing::fxaa));
        throws([&] { ponko::gpu_tier_has(ponko::gpu_tier(7), ponko::gpu_feature::compute); });
        ctx.set_graphics_quality(ponko::graphics_quality_preset(ponko::quality_level::high));
        CHECK(ctx.graphics_quality().ssr == 1 && ctx.post().ssr == 1);
        CHECK(ctx.graphics_quality().gi && !ponko::graphics_quality_preset(ponko::quality_level::medium).gi);
        auto light_q = ctx.lighting();
        light_q.shadow_resolution = 100;
        throws([&] { ctx.set_lighting(light_q); });

        auto tiles = ctx.create_shader("tiles", R"(
            fn surface(s: Surface) -> Surface {
                var out = s;
                out.albedo *= step(0.5, fract(s.uv.x * 8.0));
                return out;
            })");
        auto look = ponko::material_of(ponko::rgb(1, 1, 1));
        look.has_shader = true;
        look.shader = tiles;
        look.blend = uint32_t(ponko::blend::transparent);
        auto tiled = ctx.create_material(look);
        look.double_sided = true;
        ctx.update_material(tiled, look);
        throws([&] { ctx.create_shader("broken", "fn surface(s: Surface) -> Surface { return 1; }"); });
        // The exception says what kind of failure it was, and is still a runtime_error.
        try {
            ctx.create_shader("broken", "fn surface(s: Surface) -> Surface { return 1; }");
            CHECK(false);
        } catch (const ponko::error& e) {
            CHECK(e.kind() == PONKO_ERROR_SHADER);
            CHECK(std::string(e.what()).rfind("broken:1:", 0) == 0);
        }
        try {
            ctx.load_shader("no-such-shader.wgsl");
            CHECK(false);
        } catch (const std::runtime_error& e) {
            CHECK(ponko_last_error_kind() == PONKO_ERROR_NOT_FOUND);
            CHECK(dynamic_cast<const ponko::error*>(&e) != nullptr);
        }
    });
    const auto t = w.get<ponko::transform3d>(cubes[1]);
    CHECK(t.position.x == 2 && std::abs(t.rotation.y - std::sin(0.25f)) < 1e-5f);
    CHECK(w.get<ponko::model>(cubes[2]).mesh.id == cube.id);
    // Quaternion math matches the engine's.
    const auto q = ponko::quat_from_rotation_y(1.5707964f);
    const auto v = q * ponko::vec3{1, 0, 0};
    CHECK(std::abs(v.z + 1) < 1e-5f);
    auto tri = ponko::mesh_data({{0, 0, 0}, {1, 0, 0}, {0, 1, 0}}, {0, 1, 2});
    CHECK(tri.view().vertex_count == 3 && tri.view().normals == nullptr);
    tri.set_colors({{1, 0, 0, 1}, {0, 1, 0, 1}, {0, 0, 1, 1}});
    throws([&] { tri.set_colors({{1, 1, 1, 1}}); });
}

static void parallel_queries() {
    ponko::world w;
    for (int i = 0; i < 100000; ++i) w.spawn(i);
    std::atomic<long long> rows{0};
    w.query_par<int>([&](auto chunk) {
        auto [col] = chunk.columns();
        for (std::size_t i = 0; i < chunk.size(); ++i) col[i] *= 2;
        rows += (long long)chunk.size();
    });
    CHECK(rows == 100000);
    w.each_par([](int& n) { n += 1; });
    long long sum = 0;
    w.each([&](int n) { sum += n; });
    CHECK(sum == 100000LL * 99999LL + 100000);
    throws([&] { w.each_par([](int&) { throw std::runtime_error("par"); }); });

    // Filling a buffer from all cores: rows are numbered the same way in both queries.
    for (int i = 0; i < 5000; ++i) w.spawn(-1, 'x');
    CHECK(w.count<int>() == 105000 && w.count<int, char>() == 5000);
    std::vector<int> seq(w.count<int>()), par(w.count<int>());
    w.query<int>([&](auto chunk) { auto [n] = chunk.columns(); for (std::size_t i = 0; i < chunk.size(); ++i) seq[chunk.first() + i] = n[i]; });
    w.query_par<int>([&](auto chunk) { auto [n] = chunk.columns(); for (std::size_t i = 0; i < chunk.size(); ++i) par[chunk.first() + i] = n[i]; });
    CHECK(seq == par);
    CHECK(std::count(seq.begin(), seq.end(), -1) == 5000);
}

struct Fuel { int value; };
struct Heat { int value; };

struct Tank {};
struct Armor { int value; };

static void required_components() {
    ponko::world w;
    w.require<Tank>(Fuel{50});
    w.require<Fuel>(Heat{7});      // through: a tank gets heat too
    const auto t = w.spawn(Tank{});
    CHECK(w.get<Fuel>(t).value == 50 && w.get<Heat>(t).value == 7);
    const auto given = w.spawn(Tank{}, Fuel{1});   // given values win
    CHECK(w.get<Fuel>(given).value == 1 && w.get<Heat>(given).value == 7);
    const auto later = w.spawn(Armor{3});
    w.set(later, Tank{});          // a set that gives a Tank brings the rest
    CHECK(w.get<Fuel>(later).value == 50 && w.get<Armor>(later).value == 3);
    w.require<Tank>(Fuel{60});     // again: replaces the value
    CHECK(w.get<Fuel>(w.spawn(Tank{})).value == 60);
    // Converted built-ins can't be copied from bytes.
    bool threw = false;
    try { w.require<Tank>(ponko::sprite{}); } catch (const std::exception&) { threw = true; }
    CHECK(threw);
}

static void change_detection() {
    using list = std::vector<ponko::entity>;
    ponko::world w;
    w.track_changes<Fuel>();
    const auto a = w.spawn(Fuel{1}, Heat{1}), b = w.spawn(Fuel{2}, Heat{2}), c = w.spawn(Fuel{3});
    auto changed = [&] { list out; w.each<ponko::changed<Fuel>>([&](ponko::entity e, const Fuel&) { out.push_back(e); }); return out; };
    auto added = [&] { list out; w.each<ponko::added<Fuel>>([&](ponko::entity e, const Fuel&) { out.push_back(e); }); return out; };
    // Outside a game the reader keeps its own place: look, then move on.
    auto next = [&] { w.set_changes_since(w.advance_change_tick()); };
    CHECK(w.change_tick() == 1 && w.changes_since() == 0);
    CHECK(changed() == list{a, b, c} && added() == list{a, b, c});   // nothing seen yet: everything
    next();
    CHECK(w.change_tick() == 2 && w.changes_since() == 1);
    CHECK(changed().empty() && added().empty() && w.count<ponko::changed<Fuel>>() == 0);

    // Reads change nothing: const&, copies, const columns, get, count.
    w.each([](const Fuel&) {}); w.each([](Fuel) {}); w.each_par([](const Fuel&, const Heat&) {});
    w.query<const Fuel>([](auto chunk) {
        auto [fuel] = chunk.columns();
        static_assert(std::is_same<decltype(fuel), const Fuel*>::value, "const columns are read-only");
    });
    (void)w.get<Fuel>(a); CHECK(w.count<Fuel>() == 3);
    CHECK(changed().empty());

    // Writes do: set, a `&` parameter (every row visited), a column, mark_changed.
    w.set(b, Fuel{20}); CHECK(changed() == list{b} && added().empty());
    next();
    w.each([](Fuel&, const Heat&) {}); CHECK(changed() == list{a, b});
    next();
    w.query<Fuel>([](auto) {}); CHECK(changed() == list{a, b, c});
    next();
    w.query_par<const Heat, Fuel>([](auto) {}); CHECK(changed() == list{a, b});
    next();
    CHECK(w.mark_changed<Fuel>(c) && !w.mark_changed<Heat>(c)); CHECK(changed() == list{c});
    CHECK(w.count<ponko::changed<Fuel>>() == 1 && w.count<Heat, ponko::changed<Fuel>>() == 0);

    // A filtered loop that writes marks only the rows it visits.
    next();
    w.set(a, Fuel{5});
    w.each<ponko::changed<Fuel>>([](Fuel& f) { f.value += 1; });
    CHECK(w.get<Fuel>(a).value == 6 && w.get<Fuel>(b).value == 20 && changed() == list{a});
    // Filtered columns: runs of rows, numbered by first().
    w.mark_changed<Fuel>(c);
    std::size_t rows = 0;
    w.query<Fuel, ponko::changed<Fuel>>([&](auto chunk) { CHECK(chunk.first() == rows); rows += chunk.size(); });
    CHECK(rows == 2);

    // Added: a new component on an old entity; a filter needn't be a column.
    next();
    w.remove<Fuel>(c); w.set(c, Fuel{7}); w.set(a, Fuel{8});
    CHECK(added() == list{c} && w.count<ponko::changed<Fuel>>() == 2);
    list heated; w.each<ponko::added<Fuel>>([&](ponko::entity e, const Heat&) { heated.push_back(e); });
    CHECK(heated.empty());
    w.set(c, Heat{3});
    w.each<ponko::added<Fuel>>([&](ponko::entity e, const Heat&) { heated.push_back(e); });
    CHECK(heated == list{c});
    // Several filters must all pass; any_of needs one.
    CHECK(w.count<ponko::changed<Fuel>, ponko::added<Fuel>>() == 1);
    CHECK((w.count<ponko::any_of<ponko::changed<Fuel>, ponko::added<Fuel>>>() == 2));
    // A filter starts tracking: Heat is new to it, so all three count.
    CHECK(w.count<ponko::changed<Heat>>() == 3);

    // Removals: a removed component or a despawned entity, oldest first.
    CHECK(w.removed<Fuel>() == list{c});   // from the remove above
    next();
    CHECK(w.removed<Fuel>().empty());
    w.remove<Fuel>(a); w.despawn(b);
    CHECK(w.removed<Fuel>() == list{a, b} && w.removed<Heat>() == list{b});
    const auto seen = w.advance_change_tick();
    CHECK(w.removed_since<Fuel>(seen).empty() && w.removed_since<Fuel>(0) == list{c, a, b});
    throws([&] { (void)w.removed<Pos>(); });   // not tracked
    throws([&] { ponko::world moved(std::move(w)); (void)w.change_tick(); });

    // On all cores: each passing row once.
    ponko::world big;
    big.track_changes<int>();
    std::vector<ponko::entity> es;
    for (int i = 0; i < 50000; ++i) es.push_back(i % 2 ? big.spawn(i) : big.spawn(i, 'x'));
    big.set_changes_since(big.advance_change_tick());
    for (std::size_t i = 0; i < es.size(); i += 3) big.mark_changed<int>(es[i]);
    std::atomic<long long> sum{0}, visits{0};
    big.each_par<ponko::changed<int>>([&](const int& n) { sum += n; ++visits; });
    long long want = 0, n = 0;
    for (int i = 0; i < 50000; i += 3) { want += i; ++n; }
    CHECK(sum == want && visits == n && big.count<ponko::changed<int>>() == std::size_t(n));

    // In a game every system has its own place: each change is seen once,
    // by a reader on either side of the writer, also through commands.
    for (bool reader_first : {true, false}) {
        std::vector<std::size_t> seen_changes, seen_removed, own;
        ponko::entity target = 0;
        auto reader = [&](ponko::ctx& ctx) {
            seen_changes.push_back(ctx.world().count<ponko::changed<Fuel>>());
            seen_removed.push_back(ctx.world().removed<Fuel>().size());
        };
        auto writer = [&](ponko::ctx& ctx) {
            own.push_back(ctx.world().count<ponko::changed<Fuel>>());   // its own writes aren't news to it
            if (ctx.sim_tick() == 1) ctx.world().set(target, Fuel{9});
            if (ctx.sim_tick() == 3) ctx.set_later(target, Fuel{10});
            if (ctx.sim_tick() == 5) ctx.despawn_later(target);
        };
        ponko::game g("t", 1, 1);
        if (reader_first) g.sim_system(reader, "reader").sim_system(writer, "writer");
        else g.sim_system(writer, "writer").sim_system(reader, "reader");
        g.run_headless(8, [&](ponko::ctx& ctx) {
            ctx.world().track_changes<Fuel>();
            target = ctx.world().spawn(Fuel{0}); ctx.world().spawn(Fuel{0});
        });
        const std::size_t late = reader_first ? 1 : 0;
        std::vector<std::size_t> changes(8, 0), removals(8, 0);
        changes[0] = 2; changes[1 + late] = 1; changes[3 + late] = 1; removals[5 + late] = 1;
        CHECK(seen_changes == changes && seen_removed == removals);
        CHECK(own == std::vector<std::size_t>{2, 0, 0, 0, 0, 0, 0, 0});
    }
}

struct Hp { int value; };
struct Bullet { float speed; };

// Presence filters: with, without, or_, all_of. One entity per combination of
// four markers, labelled with the combination, so each filter has a plain C++
// predicate to compare against.
struct Hero {};
struct Foe {};
struct Slain {};
struct Spirit {};
template<int N> struct Extra {};
struct Label { unsigned value; };
template<class... Fs> static unsigned labels_seen(ponko::world& w) {
    unsigned mask = 0;
    w.each<Fs...>([&](const Label& l) { mask |= 1u << l.value; });
    return mask;
}
template<class... Fs> static unsigned labels_seen_par(ponko::world& w) {
    std::atomic<unsigned> mask{0};
    w.each_par<Fs...>([&](const Label& l) { mask.fetch_or(1u << l.value); });
    return mask.load();
}
template<class F> static unsigned labels_where(F predicate) {
    unsigned mask = 0;
    for (unsigned bits = 0; bits < 16; ++bits) if (predicate(bits)) mask |= 1u << bits;
    return mask;
}
static void presence_filters() {
    using namespace ponko;
    constexpr unsigned HERO = 1, FOE = 2, SLAIN = 4, SPIRIT = 8;
    world w;
    for (unsigned bits = 0; bits < 16; ++bits) {
        const auto e = w.spawn(Label{bits});
        if (bits & HERO) w.set(e, Hero{});
        if (bits & FOE) w.set(e, Foe{});
        if (bits & SLAIN) w.set(e, Slain{});
        if (bits & SPIRIT) w.set(e, Spirit{});
    }
    auto same = [&](unsigned want, unsigned got, unsigned par) { CHECK(want == got && want == par); };
    same(labels_where([&](unsigned b) { return b & HERO; }), labels_seen<with<Hero>>(w), labels_seen_par<with<Hero>>(w));
    same(labels_where([&](unsigned b) { return !(b & SLAIN); }), labels_seen<without<Slain>>(w), labels_seen_par<without<Slain>>(w));
    // Several filters in one list must all pass.
    same(labels_where([&](unsigned b) { return (b & HERO) && !(b & SLAIN); }),
         labels_seen<with<Hero>, without<Slain>>(w), labels_seen_par<with<Hero>, without<Slain>>(w));
    same(labels_where([&](unsigned b) { return (b & HERO) && !(b & SLAIN); }),
         labels_seen<all_of<with<Hero>, without<Slain>>>(w), labels_seen_par<all_of<with<Hero>, without<Slain>>>(w));
    same(labels_where([&](unsigned b) { return b & (HERO | FOE); }),
         labels_seen<or_<with<Hero>, with<Foe>>>(w), labels_seen_par<or_<with<Hero>, with<Foe>>>(w));
    // The named filter: a fighter that isn't slain.
    using living = all_of<or_<with<Hero>, with<Foe>>, without<Slain>>;
    same(labels_where([&](unsigned b) { return (b & (HERO | FOE)) && !(b & SLAIN); }),
         labels_seen<living>(w), labels_seen_par<living>(w));
    // An AND group inside an OR: (Hero AND Foe) OR NOT Slain.
    using either = or_<all_of<with<Hero>, with<Foe>>, without<Slain>>;
    same(labels_where([&](unsigned b) { return ((b & HERO) && (b & FOE)) || !(b & SLAIN); }),
         labels_seen<either>(w), labels_seen_par<either>(w));
    // Nesting: (Hero AND (Slain OR (Spirit AND NOT Foe))) OR Foe.
    using nested = or_<all_of<with<Hero>, or_<with<Slain>, all_of<with<Spirit>, without<Foe>>>>, with<Foe>>;
    same(labels_where([&](unsigned b) { return ((b & HERO) && ((b & SLAIN) || ((b & SPIRIT) && !(b & FOE)))) || (b & FOE); }),
         labels_seen<nested>(w), labels_seen_par<nested>(w));
    // Empty groups: all_of<> is everything, or_<> nothing.
    CHECK(labels_seen<all_of<>>(w) == 0xFFFFu && labels_seen<or_<>>(w) == 0);
    CHECK(labels_seen<or_<all_of<>, with<Hero>>>(w) == 0xFFFFu && labels_seen<all_of<or_<>, with<Hero>>>(w) == 0);

    // Counting, the lower-level query, and columns beside the filters.
    CHECK(w.count<with<Hero>>() == 8 && w.count<Label, without<Slain>>() == 8 && w.count<living>() == 6);
    std::size_t rows = 0;
    w.query<const Label, with<Hero>, without<Foe>>([&](auto chunk) { rows += chunk.size(); });
    CHECK(rows == 4);
    // A filter can name a component that is also a column.
    CHECK((w.count<Hero, with<Hero>>() == 8 && w.count<Hero, without<Hero>>() == 0));

    // Change filters and presence filters combine: both must pass.
    w.track_changes<Label>();
    w.set_changes_since(w.advance_change_tick());
    ponko::entity hero_entity = 0, plain_entity = 0;
    w.each([&](ponko::entity e, const Label& l) { if (l.value == HERO) hero_entity = e; if (l.value == 0) plain_entity = e; });
    CHECK(w.mark_changed<Label>(hero_entity) && w.mark_changed<Label>(plain_entity));
    CHECK(w.count<ponko::changed<Label>>() == 2 && w.count<ponko::changed<Label>, with<Hero>>() == 1);
    CHECK(labels_seen<ponko::changed<Label>, without<Hero>>(w) == 1u);
    // any_of picks rows by what changed, and presence filters still narrow them.
    CHECK((w.count<ponko::any_of<ponko::changed<Label>, ponko::added<Label>>, or_<with<Hero>, with<Foe>>>() == 1));

    // The same filter list again, and in a second world with other ids.
    world other;
    other.spawn(Spirit{}); other.spawn(Hero{}, Label{HERO}); other.spawn(Label{0});
    CHECK(labels_seen<with<Hero>>(other) == 1u << HERO && labels_seen<with<Hero>>(w) == labels_where([&](unsigned b) { return b & HERO; }));
    CHECK(other.count<or_<with<Hero>, with<Spirit>>>() == 2 && other.count<without<Hero>>() == 2);

    // Limits and mistakes are exceptions, never a crash.
    throws_invalid([&] { (void)w.count<with<Extra<0>>, with<Extra<1>>, with<Extra<2>>, with<Extra<3>>, with<Extra<4>>,
                                       with<Extra<5>>, with<Extra<6>>, with<Extra<7>>, with<Extra<8>>>(); }, "at most 8 `with`");
    CHECK((w.count<with<Extra<0>>, with<Extra<1>>, with<Extra<2>>, with<Extra<3>>, with<Extra<4>>,
                   with<Extra<5>>, with<Extra<6>>, with<Extra<7>>>() == 0));
    throws_invalid([&] { (void)w.count<or_<with<Hero>>, or_<with<Foe>>, or_<with<Slain>>, or_<with<Spirit>>, or_<with<Label>>>(); },
                   "at most 4 `Or`");
    throws_invalid([&] { (void)w.count<or_<all_of<with<Hero>, with<Foe>, with<Label>>, all_of<with<Slain>, with<Spirit>>>>(); },
                   "at most 4 `Or`");
    // A repeat is one slot and a contradiction matches nothing, as for a Rust tuple.
    CHECK(w.count<with<Hero>, with<Hero>>() == 8 && w.count<without<Hero>, without<Hero>>() == 8);
    CHECK(w.count<with<Hero>, without<Hero>>() == 0 && w.count<without<Hero>, with<Hero>>() == 0);
    CHECK(labels_seen<with<Hero>, with<Hero>>(w) == labels_where([&](unsigned b) { return b & HERO; }));
    CHECK(labels_seen<all_of<with<Foe>, with<Foe>>, with<Foe>>(w) == labels_where([&](unsigned b) { return b & FOE; }));
    CHECK(labels_seen_par<with<Hero>, without<Hero>>(w) == 0);
    // A failed query leaves the world usable, and the working lists working.
    CHECK(w.count<with<Hero>>() == 8);
    // A type used for the first time inside a query can't be registered there.
    throws([&] { w.each([&](const Label&) { (void)w.count<with<Extra<20>>>(); }); });
}

// Queries over more than the 8 columns the first Rust tuples had: 12 in
// `each`, and a presence filter beside them.
template<int N> struct Col { int value; };
static void wide_queries() {
    ponko::world w;
    const auto spawn = [&](bool with_hero) {
        const auto e = w.spawn(Col<0>{0}, Col<1>{1}, Col<2>{2}, Col<3>{3}, Col<4>{4}, Col<5>{5},
                               Col<6>{6}, Col<7>{7}, Col<8>{8}, Col<9>{9}, Col<10>{10}, Col<11>{11});
        if (with_hero) w.set(e, Hero{});
        return e;
    };
    spawn(false); spawn(true); spawn(true);
    auto sum = [&](auto filters) {
        int total = 0, rows = 0;
        auto visit = [&](const Col<0>& a, const Col<1>& b, const Col<2>& c, const Col<3>& d, const Col<4>& e, const Col<5>& f,
                         const Col<6>& g, const Col<7>& h, const Col<8>& i, const Col<9>& j, const Col<10>& k, Col<11>& l) {
            total += a.value + b.value + c.value + d.value + e.value + f.value + g.value + h.value + i.value + j.value + k.value + l.value;
            ++rows;
        };
        filters(visit);
        return std::pair<int, int>(total, rows);
    };
    CHECK(sum([&](auto f) { w.each(f); }) == std::pair<int, int>(66 * 3, 3));
    CHECK(sum([&](auto f) { w.each<ponko::with<Hero>>(f); }) == std::pair<int, int>(66 * 2, 2));
    CHECK(sum([&](auto f) { w.each<ponko::without<Hero>>(f); }) == std::pair<int, int>(66, 1));
}

// The allocations per frame of system `name` in a profile report's JSON
// (the average over the frames, so any allocation shows), -1 if it isn't there.
static double system_allocations(const std::string& json, const std::string& name) {
    const auto at = json.find("\"name\": \"" + name + "\"");
    if (at == std::string::npos) return -1;
    const std::string key = "\"allocs_per_frame\":";
    const auto value = json.find(key, at);
    if (value == std::string::npos) return -1;
    return std::strtod(json.c_str() + value + key.size(), nullptr);
}

// What the wrapper does for a presence-filtered query in steady state: the
// filter is built once per list and world, so a repeated call allocates
// nothing (C++ `new` and the engine's own allocations are both counted, per
// system, and must be exactly zero).
// The archetype index: 128 archetypes (one per subset of seven markers), so
// the default policy applies. Hints and the world's policy change how a
// query finds its archetypes, never what it visits.
template<class... Fs> static std::vector<unsigned> labels_in_order(ponko::world& w) {
    std::vector<unsigned> seen;
    w.each<Fs...>([&](const Label& l) { seen.push_back(l.value); });
    return seen;
}
static void query_cache_hints() {
    using namespace ponko;
    world w;
    for (unsigned bits = 0; bits < 128; ++bits) {
        const auto e = w.spawn(Label{bits});
        if (bits & 1) w.set(e, Extra<0>{});
        if (bits & 2) w.set(e, Extra<1>{});
        if (bits & 4) w.set(e, Extra<2>{});
        if (bits & 8) w.set(e, Extra<3>{});
        if (bits & 16) w.set(e, Extra<4>{});
        if (bits & 32) w.set(e, Extra<5>{});
        if (bits & 64) w.set(e, Extra<6>{});
    }
    CHECK(w.query_cache_stats().signatures == 0);
    // uncached: every archetype is tested, the index is not touched.
    const auto scanned = labels_in_order<with<Extra<0>>, without<Extra<1>>, uncached>(w);
    CHECK(scanned.size() == 32 && w.query_cache_stats().signatures == 0);
    // No hint: the world indexes the query from its second run.
    for (int i = 0; i < 3; ++i) CHECK((labels_in_order<with<Extra<0>>, without<Extra<1>>>(w) == scanned));
    auto stats = w.query_cache_stats();
    CHECK(stats.signatures == 1 && stats.indexed == 1 && stats.indices == 32 && stats.hits == 2 && stats.bytes > 0);
    // cached: a query the policy leaves alone (it matches nearly every
    // archetype) is indexed on its first run. Same entities, same order.
    const auto all = labels_in_order<uncached>(w);
    CHECK(all.size() == 128 && (labels_in_order<>(w) == all) && (labels_in_order<>(w) == all));
    CHECK(w.query_cache_stats().indexed == 1);
    CHECK((labels_in_order<cached>(w) == all) && w.query_cache_stats().indexed == 2);
    // Hints combine with every other filter, with query, count and each_par.
    CHECK((w.count<Label, cached, or_<with<Extra<2>>, with<Extra<3>>>>() == 96));
    CHECK((w.count<Label, uncached, or_<with<Extra<2>>, with<Extra<3>>>>() == 96));
    std::size_t rows = 0;
    w.query<const Label, with<Extra<6>>, cached>([&](auto chunk) { rows += chunk.size(); });
    CHECK(rows == 64);
    std::atomic<unsigned> par{0};
    w.each_par<cached, with<Extra<5>>, with<Extra<6>>>([&](const Label&) { par.fetch_add(1); });
    CHECK(par.load() == 32);
    w.track_changes<Label>();
    CHECK((w.count<ponko::changed<Label>, cached>() == 128));
    // An archetype created later is listed before the next query.
    const auto late = w.spawn(Label{1}, Extra<0>{}, Hero{});
    CHECK((labels_in_order<with<Extra<0>>, without<Extra<1>>>(w).size() == 33));
    CHECK((labels_in_order<with<Extra<0>>, without<Extra<1>>, uncached>(w).size() == 33));
    w.despawn(late);
    CHECK((labels_in_order<with<Extra<0>>, without<Extra<1>>>(w) == scanned));

    // The world's policy: off for the whole world, hints included.
    CHECK(w.query_cache_policy().min_archetypes == ponko_query_cache_policy_default().min_archetypes);
    w.set_query_cache_policy(ponko_query_cache_policy_off());
    stats = w.query_cache_stats();
    CHECK(stats.signatures == 0 && stats.bytes == 0 && w.query_cache_policy().min_archetypes == SIZE_MAX);
    const auto hits = stats.hits;
    CHECK((labels_in_order<with<Extra<0>>, without<Extra<1>>, cached>(w) == scanned));
    CHECK((labels_in_order<with<Extra<0>>, without<Extra<1>>>(w) == scanned));
    CHECK(w.query_cache_stats().hits == hits && w.query_cache_stats().signatures == 0);
    // And tuned: index from the first run.
    query_cache_policy tuned = ponko_query_cache_policy_default();
    tuned.promote_after = 1;
    w.set_query_cache_policy(tuned);
    CHECK((labels_in_order<with<Extra<0>>, without<Extra<1>>>(w) == scanned));
    CHECK(w.query_cache_stats().hits == hits + 1 && w.query_cache_policy().promote_after == 1);
    tuned.reserved[0] = 1;
    throws_invalid([&] { w.set_query_cache_policy(tuned); }, "reserved");
    tuned.reserved[0] = 0;
    tuned.max_match_percent = 101;
    w.set_query_cache_policy(tuned);
    CHECK(w.query_cache_policy().max_match_percent == 100);
}

static void presence_filters_allocate_nothing() {
    using namespace ponko;
    auto setup = [](ponko::ctx& ctx) {
        auto w = ctx.world();
        for (unsigned bits = 0; bits < 64; ++bits) {
            const auto e = w.spawn(Label{bits});
            if (bits & 1) w.set(e, Hero{});
            if (bits & 2) w.set(e, Foe{});
            if (bits & 4) w.set(e, Slain{});
        }
    };
    std::size_t each_rows = 0, query_rows = 0, count_rows = 0, every_rows = 0;
    auto each_filtered = [&](ponko::ctx& ctx) {
        auto w = ctx.world();
        each_rows = 0;
        w.each<with<Hero>>([&](const Label&) { ++each_rows; });
        w.each<or_<all_of<with<Hero>, with<Foe>>, without<Slain>>, with<Label>>([&](const Label&) { ++each_rows; });
    };
    auto query_filtered = [&](ponko::ctx& ctx) {
        query_rows = 0;
        ctx.world().query<const Label, without<Foe>>([&](auto chunk) { query_rows += chunk.size(); });
    };
    auto count_filtered = [&](ponko::ctx& ctx) {
        count_rows = ctx.world().count<all_of<or_<with<Hero>, with<Foe>>, without<Slain>>>();
    };
    // The same three without a filter, to show the report sees allocations at all.
    auto leaky = [](ponko::ctx&) { int* p = new int[4]; *static_cast<volatile int*>(p) = 7; delete[] p; };
    auto parallel_filtered = [&](ponko::ctx& ctx) { ctx.world().each_par<with<Hero>>([](const Label&) {}); };
    auto parallel_plain = [&](ponko::ctx& ctx) { ctx.world().each_par([](const Label&) {}); };
    auto every = [&](ponko::ctx& ctx) { every_rows = ctx.world().count<Label>(); };
    auto profile = [&] {
        return ponko::game("filter allocations", 1, 1)
            .sim_system(each_filtered, "each_filtered")
            .sim_system(query_filtered, "query_filtered")
            .sim_system(count_filtered, "count_filtered")
            .sim_system(every, "every")
            .sim_system(leaky, "leaky")
            .sim_system(parallel_filtered, "parallel_filtered")
            .sim_system(parallel_plain, "parallel_plain")
            .profile_headless(5, 40, setup);
    };
    // A system's count is its own thread's (and its parallel queries' workers'), so what other
    // threads allocate meanwhile never lands in it: one run, exact zeros.
    auto run = profile();
    CHECK(each_rows == 32 + 40 && query_rows == 32 && count_rows == 24 && every_rows == 64);
    const std::string json = run.report.json();
    CHECK(system_allocations(json, "leaky") >= 1.0);   // the report does see allocations
    CHECK(system_allocations(json, "each_filtered") == 0.0 && system_allocations(json, "query_filtered") == 0.0 &&
          system_allocations(json, "count_filtered") == 0.0 && system_allocations(json, "every") == 0.0);
    // On all cores the thread pool may allocate now and then; the filter must
    // not add an allocation to every call (one call per frame here).
    const double plain = system_allocations(json, "parallel_plain");
    CHECK(plain >= 0 && system_allocations(json, "parallel_filtered") >= 0);
    CHECK(system_allocations(json, "parallel_filtered") < plain + 0.5);
}

static void games() {
    // Systems, the clock, quit and exceptions.
    std::uint64_t ticks = 0; float dt = 0;
    auto sim = ponko::game("t", 1, 1).fixed_hz(50)
        .sim_system([&](ponko::ctx& ctx) {
            ++ticks; dt = ctx.dt();
            CHECK(ctx.gamepads().empty());   // no pads in headless runs
            if (ctx.sim_tick() == 2) ctx.quit();
        }, "count")
        .run_headless(100, [&](ponko::ctx& ctx) { ctx.world().spawn(Pos{1, 1}); });
    CHECK(ticks == 3 && dt > .019f && dt < .021f && sim.size() == 1);
    // The returned world knows the game's components.
    sim.each([](const Pos& p) { CHECK(p.x == 1); });
    throws([] { ponko::game("t", 1, 1).run_headless(1, [](ponko::ctx&) { throw std::runtime_error("setup"); }); });
    bool second = false;
    throws([&] { ponko::game("t", 1, 1).sim_system([](ponko::ctx&) { throw std::runtime_error("tick"); })
                     .sim_system([&](ponko::ctx&) { second = true; }).run_headless(5); });
    CHECK(!second);
    throws([] { ponko::game("t", 1, 1).fixed_hz(0); });
    throws([] { ponko::game("t", 1, 1).remove_system("nope"); });
    ponko::game g("t", 1, 1);
    g.run_headless(1);
    throws([&] { g.run_headless(1); });

    // Commands from inside a loop (Bullet is first used there); spatial
    // queries; random streams; built-ins.
    std::vector<ponko::grid_hit> hits;
    std::size_t near = 0;
    std::uint64_t first_random = 0;
    auto w = ponko::game("t", 1, 1).spatial_grid(16).seed(3)
        .sim_system([&](ponko::ctx& ctx) {
            ctx.world().each([&](ponko::entity e, const Hp& hp) {
                if (hp.value <= 0) { ctx.despawn_later(e); ctx.spawn_later(Hp{100}, Bullet{2}); }
            });
            ctx.spatial_radius({45, 0}, 16, hits);
            near = hits.size();
            CHECK(ctx.spatial_nearest({1, 0}, 100).has_value());
            CHECK(!ctx.spatial_nearest({1e6f, 0}, 1).has_value());
            first_random = ctx.random().of(7).u64();
            ctx.quit();
        })
        .run_headless(10, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            std::uint8_t px[16] = {};
            auto tex = ctx.create_texture(2, 2, px, sizeof px);
            for (int x = 0; x < 10; ++x)
                world.spawn(Hp{x % 2 ? 5 : 0}, ponko::transform_at({x * 10.0f, 0}),
                            ponko::sprite_of(tex, ponko::colors::red, float(x)));
        });
    CHECK(w.size() == 10);
    CHECK(near == 4);
    long long total = 0;
    w.each([&](const Hp& hp) { total += hp.value; });
    CHECK(total == 5 * 5 + 5 * 100);
    CHECK(w.count<Hp, Bullet>() == 5);
    CHECK(first_random == ponko::random(0).of(7).u64() || first_random != 0);

    // set_later and remove_later, also for types first used inside a loop.
    auto changed = ponko::game("t", 1, 1)
        .sim_system([](ponko::ctx& ctx) {
            ctx.world().each([&](ponko::entity e, Hp& hp) {
                if (hp.value == 1) ctx.set_later(e, Vel{1, 1});
                if (hp.value == 2) ctx.remove_later<Tag>(e);
            });
        })
        .run_headless(1, [](ponko::ctx& ctx) { ctx.world().spawn(Hp{1}); ctx.world().spawn(Hp{2}, Tag{}); });
    CHECK(changed.count<Vel>() == 1 && changed.count<Tag>() == 0);
}

static void grid_views_match_engine_queries() {
    ponko::grid g(8);
    ponko::rng r(5);
    std::vector<ponko::grid_item> items;
    for (std::uint32_t i = 0; i < 20000; ++i)
        items.push_back({{i, 0}, {r.range(-500, 500), r.range(-500, 500)}, i});
    g.rebuild(items);
    auto view = g.view();
    CHECK(view.size() == items.size());
    std::vector<ponko::grid_item> engine;
    for (int q = 0; q < 300; ++q) {
        const ponko::vec2 c{r.range(-600, 600), r.range(-600, 600)};
        const float radius = q == 1 ? std::numeric_limits<float>::infinity()
                           : q == 2 ? std::numeric_limits<float>::max()
                           : q % 50 == 0 ? 2000.0f
                                         : r.range(0, 40);
        g.radius(c, radius, engine);
        std::vector<std::uint32_t> a, b;
        for (auto& e : engine) a.push_back(e.data);
        view.for_each_in_radius(c, radius, [&](const ponko::grid_item& e) { b.push_back(e.data); });
        std::sort(a.begin(), a.end());
        std::sort(b.begin(), b.end());
        CHECK(a == b);
    }
    throws([&] { ponko::grid_view<ponko::grid_hit> wrong(PonkoGridView{nullptr, 20, nullptr, nullptr, 1, 0, 0, 0, 0, 0}); });
}

struct Died { ponko::entity who; std::uint64_t tick; };
struct Never { int x; };

static void events() {
    // Sent from inside a loop (the first send is the type's first use), read
    // by a later system in the same tick, once each.
    std::vector<std::uint64_t> seen;
    auto w = ponko::game("t", 1, 1)
        .sim_system([](ponko::ctx& ctx) {
            ctx.world().each([&](ponko::entity e, const Hp& hp) {
                if (hp.value <= 0) ctx.send(Died{e, ctx.sim_tick()});
            });
        }, "deaths")
        .sim_system([&](ponko::ctx& ctx) {
            for (const Died& d : ctx.read<Died>()) { seen.push_back(d.tick); ctx.despawn_later(d.who); }
            CHECK(ctx.read<Died>().empty());
            CHECK(ctx.read<Never>().empty());
        }, "funerals")
        .run_headless(3, [](ponko::ctx& ctx) {
            for (int h : {0, 5, -1}) ctx.world().spawn(Hp{h});
        });
    CHECK(w.size() == 1);
    CHECK((seen == std::vector<std::uint64_t>{0, 0}));
}

static void rng_matches_rust() {
    // The same numbers as Rust's Rng (pinned in crates/ponko_base/src/random.rs).
    ponko::rng r(42);
    CHECK(r.u64() == 0xc757960b442b0ac3ull);
    CHECK(r.u64() == 0x4bb22a7f77ff8c6cull);
    CHECK(r.u64() == 0x04950439d3c5eafeull);
    CHECK(ponko::random(7).stream(3).u64() == 0x6045c0e00af2e148ull);
    ponko::rng f(1);
    for (int i = 0; i < 1000; ++i) { float x = f.f32(); CHECK(x >= 0 && x < 1); CHECK(f.below(10) < 10); }
    // unit_vec2: the same bits as Rust's (pinned in crates/ponko_base/src/random.rs), no sin or cos involved.
    ponko::rng d(42);
    const std::uint32_t expected[4][2] = {
        {0xbf7ffc9fu, 0xbc266865u}, {0x3f2e9265u, 0xbf3b3eb5u}, {0xbf70cf38u, 0x3eadbea9u}, {0xbd82aa6bu, 0xbf7f7a7au}};
    for (const auto& want : expected) {
        const ponko::vec2 v = d.unit_vec2();
        std::uint32_t got[2];
        std::memcpy(&got[0], &v.x, 4);
        std::memcpy(&got[1], &v.y, 4);
        CHECK(got[0] == want[0] && got[1] == want[1]);
    }
    // The helpers: the same bits too.
    ponko::rng h(42);
    std::vector<int> deck{0, 1, 2, 3, 4, 5, 6, 7};
    h.shuffle(deck);
    CHECK((deck == std::vector<int>{4, 7, 5, 1, 3, 0, 2, 6}));
    CHECK((h.pick_many(deck, 3) == std::vector<int>{5, 6, 7}));
    CHECK(*h.pick(deck) == 7);
    const std::vector<std::pair<int, float>> loot{{10, 6.0f}, {20, 3.0f}, {30, 1.0f}};
    CHECK(*h.weighted(loot) == 10);
    CHECK(h.int_between(1, 6) == 1);
    std::vector<float> numbers;
    const auto add = [&](std::initializer_list<float> more) { numbers.insert(numbers.end(), more); };
    add({h.range(-3.1f, 7.7f)});
    add({h.around(1.0f, 0.1f)});
    add({h.normal(1.75f, 0.07f)});
    const ponko::vec3 way = h.unit_vec3();
    add({way.x, way.y, way.z});
    const ponko::vec2 disk = h.in_circle(40.0f), box = h.in_rect({{10, 20}, {10.0f + 33.3f, 20.0f + 44.4f}});
    add({disk.x, disk.y, box.x, box.y});
    const ponko::vec3 ball = h.in_sphere(3.0f), pellet = h.in_cone({1, 2, -3}, 0.3f);
    add({ball.x, ball.y, ball.z, pellet.x, pellet.y, pellet.z});
    const ponko::color near = h.color_near({0.2f, 0.7f, 0.3f, 1.0f}, 0.05f);
    add({near.r, near.g, near.b});
    const std::vector<std::uint32_t> pinned{
        0x4085058du, 0x3f863388u, 0x3fde8dd7u, 0x3e42b598u, 0x3e9e53a6u, 0xbf6e895au, 0x4144d56bu, 0x41e1ba19u,
        0x4216fd12u, 0x41acc28bu, 0xbfa476b6u, 0xc01e5e59u, 0x3f0e1dd4u, 0x3ebc91deu, 0x3f176234u, 0xbf37a7d1u,
        0x3e545fbdu, 0x3f2a8867u, 0x3ea00083u};
    CHECK(numbers.size() == pinned.size());
    for (std::size_t i = 0; i < std::min(numbers.size(), pinned.size()); ++i) {
        std::uint32_t bits;
        std::memcpy(&bits, &numbers[i], 4);
        CHECK(bits == pinned[i]);
    }
    const std::vector<int> none;
    CHECK(h.pick(none) == nullptr);
    const std::vector<std::pair<int, float>> nothing{{1, 0.0f}, {2, NAN}, {3, -1.0f}};
    CHECK(h.weighted(nothing) == nullptr);
}

static void attachments() {
    // Chains follow their root; orphans are despawned with it.
    ponko::entity root = 0, arm = 0, hand = 0;
    ponko::transform2d seen{};
    auto w = ponko::game("t", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            auto world = ctx.world();
            auto t = world.get<ponko::transform2d>(root);
            t.position.x += 1;
            world.set(root, t);
            if (ctx.sim_tick() == 2) ctx.despawn_later(root);
        })
        .add_builtin(ponko::phase::after_physics, ponko::systems::follow_attachments)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 1) seen = ctx.world().get<ponko::transform2d>(hand);
        })
        .run_headless(3, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            root = world.spawn(ponko::transform_at({5, 5}));
            arm = world.spawn(ponko::transform_at({0, 0}), ponko::attach_to(root, {1, 0}));
            hand = world.spawn(ponko::transform_at({0, 0}), ponko::attach_to(arm, {0, 1}, 0.5f));
        });
    CHECK(seen.position == (ponko::vec2{8, 6}) && seen.rotation == 0.5f);
    CHECK(ponko::bits(ponko::entity_of(arm)) == arm);
    CHECK(!w.alive(root) && !w.alive(arm) && !w.alive(hand));
}

static void hierarchy() {
    // Children keep their order; a moved root carries its subtree; despawn takes it all.
    ponko::world w;
    const auto root = w.spawn(ponko::transform_at({10, 0}));
    const auto a = w.spawn(ponko::transform_at({11, 0}));
    const auto b = w.spawn(ponko::transform_at({12, 0}));
    w.set_parent(a, root);
    w.set_parent(b, root);
    w.set_child_index(b, 0);
    CHECK((w.children(root) == std::vector<ponko::entity>{b, a}));
    CHECK(w.parent(a) == root && !w.parent(root));
    CHECK((w.ancestors(a) == std::vector<ponko::entity>{root}));
    bool threw = false;
    try { w.set_parent(root, a); } catch (const ponko::error&) { threw = true; }
    CHECK(threw);
    auto t = w.get<ponko::transform2d>(root);
    t.position.y = 3;
    w.set(root, t);
    w.update_hierarchy();
    CHECK(w.get<ponko::transform2d>(b).position == (ponko::vec2{12, 3}));
    CHECK(w.remove_parent(a) && !w.remove_parent(a));
    CHECK(w.despawn_recursive(root) == 2 && w.alive(a));
}

static void hierarchy_commands() {
    // despawn_recursive_later takes the subtree as it is when the commands apply.
    ponko::entity root = 0, a = 0, b = 0, joined = 0;
    auto w = ponko::game("t", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 1) return;
            ctx.despawn_recursive_later(root);
            auto world = ctx.world();
            world.set_parent(joined, root);
            world.remove_parent(b);
        })
        .run_headless(2, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            root = world.spawn(ponko::transform_at({10, 0}));
            a = world.spawn(ponko::transform_at({11, 0}));
            b = world.spawn(ponko::transform_at({12, 0}));
            joined = world.spawn(ponko::transform_at({13, 0}));
            world.set_parent(a, root);
            world.set_parent(b, root);
        });
    CHECK(!w.alive(root) && !w.alive(a) && !w.alive(joined) && w.alive(b));
}

static void attachments3d() {
    // A 3D chain follows its parent, turned with it.
    ponko::entity base = 0, arm = 0;
    ponko::transform3d seen{};
    ponko::game("t", 1, 1)
        .add_builtin(ponko::phase::after_physics, ponko::systems::follow_attachments)
        .sim_system([&](ponko::ctx& ctx) { seen = ctx.world().get<ponko::transform3d>(arm); })
        .run_headless(1, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            base = world.spawn(ponko::transform3d_at({10, 0, 0}, ponko::quat_from_rotation_y(1.5707964f)));
            arm = world.spawn(ponko::transform3d_at({0, 0, 0}),
                              ponko::attach3d_to(base, ponko::transform3d_at({0, 2, -5})));
        });
    CHECK(std::fabs(seen.position.x - 5) < 1e-4f && std::fabs(seen.position.y - 2) < 1e-4f &&
          std::fabs(seen.position.z) < 1e-4f);
}

static void physics() {
    // A ball drops through a sensor onto the floor; queries and events work from C++.
    ponko::entity ball = 0, floor = 0, sensor = 0;
    std::vector<ponko::collision> started;
    std::optional<ponko::ray_hit> hit;
    std::optional<float> mass;
    bool kicked_nothing = true;
    auto w = ponko::game("t", 1, 1)
        .physics({0, 980})
        .sim_system([&](ponko::ctx& ctx) {
            for (const auto& c : ctx.collisions_started()) started.push_back(c);
            if (ctx.sim_tick() == 1) {
                hit = ctx.cast_ray({150, 0}, {0, 1}, 1000);
                mass = ctx.mass(ball);
                kicked_nothing = ctx.apply_impulse(12345, {1, 0});
                std::vector<PonkoEntity> at;
                ctx.entities_at({150, 300}, at);
                CHECK(at.size() == 1 && ponko::bits(at[0]) == floor);
            }
        })
        .run_headless(120, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            auto bouncy = ponko::circle_collider(10);
            bouncy.restitution = 0;
            ball = world.spawn(ponko::transform_at({0, 0}), ponko::dynamic_body(), bouncy, ponko::velocity{});
            auto trigger = ponko::rect_collider({80, 20});
            trigger.sensor = true;
            sensor = world.spawn(ponko::transform_at({0, 100}), ponko::fixed_body(), trigger);
            floor = world.spawn(ponko::transform_at({0, 300}), ponko::fixed_body(), ponko::rect_collider({400, 20}));
        });
    CHECK(std::fabs(w.get<ponko::transform2d>(ball).position.y - 280) < 2);
    CHECK(std::fabs(w.get<ponko::velocity>(ball).linear.y) < 5);
    CHECK(w.get<ponko::rigid_body>(floor).kind == PONKO_BODY_FIXED);
    CHECK(w.get<ponko::collider>(sensor).sensor);
    auto touched = [&](ponko::entity a, ponko::entity b) {
        return std::any_of(started.begin(), started.end(), [&](const ponko::collision& c) {
            const auto x = ponko::bits(c.a), y = ponko::bits(c.b);
            return (x == a && y == b) || (x == b && y == a);
        });
    };
    CHECK(touched(ball, sensor) && touched(ball, floor));

    // A wedge, flat side down, comes to rest on it (as tests/physics.rs).
    ponko::entity wedge = 0;
    auto rested = ponko::game("t", 1, 1).physics({0, 980}).run_headless(240, [&](ponko::ctx& ctx) {
        auto world = ctx.world();
        auto shape = ponko::polygon_collider({{-30, 15}, {30, 15}, {-30, -15}});
        shape.friction = 0.9f;
        wedge = world.spawn(ponko::transform_at({0, 0}), ponko::dynamic_body(), shape);
        world.spawn(ponko::transform_at({0, 200}), ponko::fixed_body(), ponko::rect_collider({400, 20}));
    });
    const auto t = rested.get<ponko::transform2d>(wedge);
    CHECK(std::fabs(t.position.y - 175) < 1.5f && std::fabs(t.rotation) < 0.01f);
    CHECK(rested.collider_points(wedge).size() == 3);
    CHECK(rested.get<ponko::collider>(wedge).shape == PONKO_SHAPE_POLYGON);
    CHECK(rested.get<ponko::collider>(wedge).friction == 0.9f);
    throws([] { ponko::polygon_collider({{0, 0}, {1, 0}}); });
    CHECK(hit && ponko::bits(hit->entity) == floor && std::fabs(hit->distance - 290) < 1e-3f);
    CHECK(mass && std::fabs(*mass - 314.159f) < 1);
    CHECK(!kicked_nothing);
    // Bad values are rejected, not simulated.
    auto flat = ponko::rect_collider({10, 0});
    throws([&] { w.set(floor, flat); });
}

static void phases() {
    // add(phase::before_physics) feeds this tick's step; a sim_system, even
    // one added before physics3d, runs after the step (as tests/phases.rs).
    ponko::entity ball = 0;
    float before = -1, after = -1;
    ponko::game("t", 1, 1)
        .fixed_hz(50)
        .sim_system([&](ponko::ctx& ctx) { after = ctx.world().get<ponko::transform3d>(ball).position.x; }, "watch")
        .add(ponko::phase::before_physics, [&](ponko::ctx& ctx) {
            before = ctx.world().get<ponko::transform3d>(ball).position.x;
            ctx.world().set(ball, ponko::velocity3d{{5, 0, 0}, {0, 0, 0}});
        }, "kick")
        .physics3d({0, 0, 0})
        .run_headless(1, [&](ponko::ctx& ctx) {
            ball = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}), ponko::dynamic_body3d(),
                                     ponko::sphere_collider(0.5f), ponko::velocity3d{{0, 0, 0}, {0, 0, 0}});
        });
    CHECK(before == 0);
    CHECK(std::fabs(after - 5.0f / 50.0f) < 1e-3f);
    throws([] { ponko::game("t", 1, 1).add(ponko::phase::frame, [](ponko::ctx&) {}, "bad", 2); });
}

// A plugin with startup work, and one that only adds systems.
struct ScoreArea {
    std::string* log;
    void build(ponko::game& game) const {
        game.sim_system([log = log](ponko::ctx&) { *log += 'a'; }, "score");
    }
    void setup(ponko::ctx&) const { *log += 's'; }
};
struct KickArea {
    std::string* log;
    void build(ponko::game& game) const {
        game.add(ponko::phase::before_physics, [log = log](ponko::ctx&) { *log += 'b'; }, "kick");
    }
};

static void plugins_setups_and_system_ids() {
    // Plugins build at once and set up in the order they were added, with
    // setup() callbacks in between and the run setup last. The phase, not
    // the plugin order, decides when their systems run.
    std::string log;
    ponko::game("t", 1, 1)
        .plugin(ScoreArea{&log})
        .setup([&](ponko::ctx&) { log += 'c'; })
        .plugin(KickArea{&log})
        .run_headless(2, [&](ponko::ctx&) { log += 'r'; });
    CHECK(log == "scrbaba");
    // setup() alone runs with zero ticks, and applies its commands.
    auto w = ponko::game("t", 1, 1).setup([](ponko::ctx& ctx) { ctx.spawn_later(Pos{1, 2}); }).run_headless(0);
    CHECK(w.size() == 1);

    // Ids: two systems from the same function are told apart.
    log.clear();
    ponko::game g("t", 1, 1);
    auto mark = [&](char c) { return [&log, c](ponko::ctx&) { log += c; }; };
    ponko::system_id first = g.add_system(ponko::phase::after_physics, mark('1'), "same");
    ponko::system_id second = g.add_system(ponko::phase::after_physics, mark('2'), "same");
    CHECK(first != second && first.bits != 0);
    g.remove(first).remove(first);                  // twice is fine
    g.remove(ponko::systems::draw_sprites)
        .remove(ponko::systems::update_animators)
        .remove(ponko::systems::step_navmesh3d);    // not installed: nothing happens
    throws([&] { g.remove_system("ponko::ecs::draw_sprites"); });   // already gone
    g.run_headless(2);
    CHECK(log == "22");
    throws([&] { g.setup([](ponko::ctx&) {}); });   // already run
    throws([&] { g.plugin(KickArea{&log}); });
    throws([] { ponko::game("t", 1, 1).add_system(ponko::phase::frame, [](ponko::ctx&) {}, "bad", 2); });
    CHECK(ponko::systems::draw_sprites.bits == PONKO_SYSTEM_DRAW_SPRITES);
}

static void vehicles() {
    // A box car on raycast wheels settles on its suspension, then drives
    // off; the vehicle is a query column (as tests/vehicle3d.rs).
    ponko::entity car = 0;
    std::optional<ponko::vec3> center;
    auto w = ponko::game("t", 1, 1)
        .add(ponko::phase::before_physics, [](ponko::ctx& ctx) {
            if (ctx.sim_tick() < 100) return;
            ctx.world().each([](ponko::vehicle3d& v) {
                v.wheels[2].motor_torque = v.wheels[3].motor_torque = 500;
                v.wheels[0].steer_angle = v.wheels[1].steer_angle = 0.2f;
            });
        }, "drive")
        .physics3d({0, -9.81f, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 99) center = ctx.center_of_mass3d(car);
        }, "probe")
        .run_headless(200, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            world.spawn(ponko::transform3d_at({0, -0.5f, 0}), ponko::fixed_body3d(), ponko::box_collider({200, 1, 200}));
            const float x = 0.8f, y = -0.3f, z = 1.3f, r = 0.35f;
            car = world.spawn(ponko::transform3d_at({0, 1, 0}),
                              ponko::with_center_of_mass(ponko::with_mass(ponko::dynamic_body3d(), 1200), {0, -0.3f, 0}),
                              ponko::box_collider({1.8f, 0.6f, 4.2f}),
                              ponko::vehicle({ponko::wheel({-x, y, -z}, r), ponko::wheel({x, y, -z}, r),
                                               ponko::wheel({-x, y, z}, r), ponko::wheel({x, y, z}, r)}));
        });
    CHECK(center && std::fabs(center->y - 0.5f) < 0.02f);
    const auto v = w.get<ponko::vehicle3d>(car);
    const auto t = w.get<ponko::transform3d>(car);
    CHECK(v.wheel_count == 4 && v.wheels[0].grounded && ponko::rpm(v.wheels[3]) > 50);
    CHECK(t.position.z < -3 && t.position.x > 0.2f && t.position.y > 0.7f && t.position.y < 0.9f);
    CHECK(std::fabs(ponko::wheel_pose(v.wheels[0], t).position.y - 0.35f) < 0.05f);
    CHECK(ponko::evaluate(v.wheels[0].forward_friction, 0.4f) == 1);
    throws([] { ponko::vehicle({ponko::wheel({}, 1), ponko::wheel({}, 1), ponko::wheel({}, 1), ponko::wheel({}, 1),
                                 ponko::wheel({}, 1), ponko::wheel({}, 1), ponko::wheel({}, 1), ponko::wheel({}, 1),
                                 ponko::wheel({}, 1)}); });
}

static void lockstep() {
    // Two games over UDP on localhost see the same inputs, tick for tick.
    struct Order { std::uint32_t tick; float x; };
    struct Seen { std::uint64_t sum = 0; std::uint32_t others = 0, player = 9; bool desync = false; std::size_t loaded = 0; };
    // Both peers load it in setup and again at tick 50, in a sim system:
    // places every peer runs, so the loads keep them in step.
    ponko::game("scene", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ctx.world().spawn(ponko::transform_at({1, 2}));
        ctx.world().spawn(ponko::transform_at({3, 4}));
        ctx.save_scene("test-cpp-lockstep.json");
    });
    auto play = [](ponko::game& g, Seen& seen) {
        g.sim_system([&seen](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 50) {
                ctx.world().spawn(ponko::transform_at({5, 6}));
                ctx.load_scene("test-cpp-lockstep.json");
                seen.loaded = ctx.world().size();
            }
            seen.player = ctx.player();
            ctx.set_input(Order{std::uint32_t(ctx.sim_tick()), float(ctx.player())});
            for (std::uint32_t p = 0; p < ctx.players(); ++p)
                if (auto o = ctx.input<Order>(p)) {
                    seen.sum += o->tick * (p + 1);
                    if (p != ctx.player()) ++seen.others;
                }
            seen.desync = ctx.desynced();
        });
        g.run_headless(200, [](ponko::ctx& ctx) { ctx.load_scene("test-cpp-lockstep.json"); });
    };
    std::uint16_t port = 0;
    Seen host_seen, guest_seen;
    std::uint16_t web = 0;
    ponko::game host("host", 1, 1);
    host.lockstep_host("127.0.0.1:0", 2, 2, 30, &port).lockstep_accept_web("127.0.0.1:0", &web);
    CHECK(port != 0 && web != 0);
    std::thread host_thread([&] { play(host, host_seen); });
    ponko::game guest("guest", 1, 1);
    guest.lockstep_join_web(("ws://127.0.0.1:" + std::to_string(web)).c_str()); // as a web build does
    play(guest, guest_seen);
    host_thread.join();
    CHECK(host_seen.player == 0 && guest_seen.player == 1);
    CHECK(host_seen.sum == guest_seen.sum && host_seen.others > 150 && guest_seen.others > 150);
    CHECK(!host_seen.desync && !guest_seen.desync);
    CHECK(host_seen.loaded == 2 && guest_seen.loaded == 2);
    throws([] { ponko::game("t", 1, 1).lockstep_host("127.0.0.1:0", 1); });
    throws_invalid([] { ponko::game("t", 1, 1).lockstep_accept_web("127.0.0.1:0"); }, "host first");
    throws([] { ponko::game("t", 1, 1).lockstep_steam_host(480, 2); });   // built without `steam`
}

static void streaming() {
    ponko::cell_streamer cells(10, 25, 40);
    cells.update({5, 0, 5}, 2);
    CHECK(cells.to_load().size() == 2 && cells.to_load()[0].x == 0 && cells.to_load()[0].z == 0);
    cells.update({5, 0, 5}, 1000);
    CHECK(cells.loaded_count() > 2 && cells.is_loaded({1, 0}) && !cells.is_loaded({9, 9}));
    cells.update({5000, 0, 5}, 1000);
    CHECK(!cells.to_drop().empty() && !cells.is_loaded({0, 0}));
    CHECK(cells.corner({2, -1}).x == 20 && cells.corner({2, -1}).z == -10);
    cells.clear();
    CHECK(cells.loaded_count() == 0);
    throws([] { ponko::cell_streamer(0, 1, 1); });
    throws([] { ponko::terrain_tile_data(std::vector<float>(8, 0.0f), 4); });
    ponko::heightfield slope({0, 2, 0, 2}, 1);
    CHECK(std::abs(*slope.height_at(0.5f, 0.5f) - 1) < 1e-5f && slope.normal_at(0.5f, 0.5f)->x < 0);
    CHECK(!slope.height_at(2, 0.5f) && !slope.normal_at(-1, 0));
    throws([] { ponko::heightfield({0, 0, 0}, 1); });
    ponko::game("height map", 64, 64).run_headless(0, [](ponko::ctx& ctx) {
        ponko::heightfield tile({0, 1, 0, 1, 2, 1, 0, 1, 0}, 4);
        throws_kind([&] { ctx.write_terrain_heights(tile, {2, 2}); }, PONKO_ERROR_INVALID);
        auto desc = ponko::terrain_height_map_of({0, 0}, {16, 16}, 17, 17);
        CHECK(desc.texels_x == 17 && desc.outside == 0);
        desc.outside = -3;
        ctx.create_terrain_height_map(desc);
        CHECK(ctx.write_terrain_heights(tile, {2, 2}) == 25);
        CHECK(ctx.write_terrain_heights(tile, {2, 2}, {2, 2}, {4, 4}) == 9);
        CHECK(ctx.write_terrain_heights(tile, {2, 2}, {10, 10}, {12, 12}) == 0);
        CHECK(ctx.clear_terrain_heights({0, 0}, {4, 4}) == 16);
        throws([&] { ctx.clear_terrain_heights({4, 4}, {0, 0}); });
        throws([&] { ctx.create_terrain_height_map(ponko::terrain_height_map_of({0, 0}, {16, 16}, 1, 17)); });
        ctx.free_terrain_height_map();
        ctx.free_terrain_height_map();
        throws([&] { ctx.clear_terrain_heights({0, 0}, {1, 1}); });
    });
    ponko::game("stream", 64, 64).run_headless(0, [](ponko::ctx& ctx) {
        auto ground = ctx.create_material(ponko::material_of(ponko::colors::white));
        // Built on another thread, uploaded on the game's.
        auto data = std::async(std::launch::async, [] { return ponko::terrain_tile_data(std::vector<float>(33 * 33, 1.0f), 64); });
        auto tile = ctx.upload_terrain_tile(data.get(), ground);
        CHECK(tile.lod_distance == 64 && ctx.is_mesh_live(tile.lods[0]));
        ctx.free_terrain_tile(tile);
        CHECK(!ctx.is_mesh_live(tile.lods[0]) && !ctx.is_mesh_live(tile.lods[3]));
        auto cube = ctx.create_mesh(ponko::mesh_data::cube(1), ground);
        CHECK(ctx.mesh_shadows(cube));
        ctx.set_mesh_shadows(cube, false);
        CHECK(!ctx.mesh_shadows(cube));
        ctx.free_mesh(cube);
        ctx.free_mesh(cube);
        CHECK(!ctx.is_mesh_live(cube));
    });
}

static void model_material_overrides() {
    ponko::game("overrides", 64, 64).run_headless(2, [](ponko::ctx& ctx) {
        auto gold = ctx.create_material(ponko::material_of(ponko::rgb(1, .8f, .2f)));
        auto wood = ctx.create_material(ponko::material_of(ponko::rgb(.5f, .3f, .1f)));
        auto cube = ctx.create_plain_mesh(ponko::mesh_data::cube(1));
        CHECK(ctx.is_mesh_live(cube));
        auto e = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}), ponko::model_of(cube));
        CHECK(!ctx.model_material(e));
        ctx.set_model_material(e, gold);
        CHECK(ctx.model_material(e) && ctx.model_material(e)->id == gold.id);
        throws([&] { ctx.set_model_material(e, ponko::material{99}); });
        ctx.clear_model_material(e);
        CHECK(!ctx.model_material(e));

        CHECK(ctx.model_part_materials(e).empty());
        ctx.set_model_part_materials(e, {{3, gold}, {0, wood}, {3, wood}});
        auto parts = ctx.model_part_materials(e);
        CHECK(parts.size() == 2 && parts[0].first == 0 && parts[0].second.id == wood.id);
        CHECK(parts[1].first == 3 && parts[1].second.id == wood.id);
        throws([&] { ctx.set_model_part_materials(e, {{0, ponko::material{99}}}); });
        CHECK(ctx.model_part_materials(e).size() == 2);
        ctx.set_model_part_materials(e, {});
        CHECK(ctx.model_part_materials(e).empty());
        // Left on for the frames after setup.
        ctx.set_model_material(e, gold);
        ctx.set_model_part_materials(e, {{0, wood}});
    });
}

static void native_control_method() {
    auto echo = [](ponko::ctx&, std::string_view params) { return std::string(params); };
    ponko::game("c++ control", 1, 1)
        .control_endpoint(true)
        .control_method("example.echo", "Echo parameters", echo)
        .run_headless(0, [](ponko::ctx& ctx) { CHECK(ctx.control_port().value_or(0) != 0); });
    bool refused = false;
    try {
        ponko::game("c++ reserved method", 1, 1)
            .control_method("debug.custom", "Reserved", echo)
            .run_headless(0, [](ponko::ctx&) { CHECK(false); });
    } catch (const ponko::error& error) {
        refused = std::string_view(error.what()).find("one of the engine's namespaces") != std::string_view::npos;
    }
    CHECK(refused);
}

static void asset_streaming() {
    ponko::game("streaming", 1, 1).debug_toggle("debug.paths", true).run_headless(0, [](ponko::ctx& ctx) {
        ctx.set_deterministic_uploads(true);
        ctx.set_upload_budget(std::nullopt);
        CHECK(!ctx.stream_texture("crab.png"));
        CHECK(ctx.asset_state(ponko::residency_kind::texture, "crab.png") == ponko::asset_state::loading);
        ctx.finish_uploads();
        auto crab = ctx.stream_texture("crab.png");
        CHECK(crab && crab->width > 0 && ctx.is_live(*crab));
        CHECK(ctx.asset_state(ponko::residency_kind::texture, "crab.png") == ponko::asset_state::resident);
        CHECK(!ctx.upload_stats().has_budget && ctx.upload_stats().pending == 0);
        const ponko::upload_stats_ex uploads = ctx.upload_stats_ex();  // the GPU's own times: none headless
        CHECK(uploads.stats.pending == 0 && !uploads.gpu_upload_timing && !uploads.has_gpu_created_ms);
        CHECK(ctx.resident_texture("crab.png").id == crab->id);
        CHECK(ctx.is_resident(ponko::residency_kind::texture, "crab.png"));
        ctx.set_residency_budget(ponko::residency_kind::texture, 1);
        auto r = ctx.residency(ponko::residency_kind::texture);
        CHECK(r.has_budget && r.budget == 1 && r.resident == 1 && r.over_budget_bytes > 0);  // asked for this tick
        auto house = ctx.resident_mesh("models/house.glb", true);
        CHECK(ctx.is_live(house) && ctx.residency(ponko::residency_kind::mesh).pinned == 1);
        ctx.unpin_resident(ponko::residency_kind::mesh, "models/house.glb");
        CHECK(!ctx.stream_mesh("models/nope.glb"));
        ctx.finish_uploads();
        CHECK(ctx.asset_state(ponko::residency_kind::mesh, "models/nope.glb") == ponko::asset_state::failed);
        CHECK(ctx.asset_error(ponko::residency_kind::mesh, "models/nope.glb").find("nope.glb") != std::string::npos);
        CHECK(ctx.asset_error(ponko::residency_kind::mesh, "models/house.glb").empty());
        ponko::streamed_asset assets[3]{};
        char names[128]{};
        std::size_t name_bytes = 0;
        CHECK(ctx.streamed_assets_into(assets, 3, names, sizeof names, name_bytes) == 3);
        CHECK(name_bytes <= sizeof names);
        CHECK(std::string_view(names + assets[0].name_offset, assets[0].name_len) == "models/house.glb");
        CHECK(assets[0].has_handle && assets[0].id == house.id);
        CHECK(std::string_view(names + assets[2].name_offset, assets[2].name_len) == "crab.png");
        CHECK(assets[2].has_handle && assets[2].id == crab->id);
        ponko::mesh_cost cost{};
        CHECK(ctx.mesh_costs_into(&cost, 1, names, sizeof names, name_bytes) == 0 && name_bytes == 0);

        auto debug = ctx.debug();
        debug.set_enabled(true);
        CHECK(debug.toggled("debug.paths"));
        debug.set_toggle("debug.paths", false);
        CHECK(!debug.toggled("debug.paths"));
        auto style = ponko::debug_draw::style_ex(ponko::draw_space::screen);
        CHECK(style.space == PONKO_DRAW_SPACE_SCREEN);
        debug.line_ex({0, 0}, {10, 10}, ponko::colors::white, style);
        CHECK(debug.stats().lines_2d == 1);

        auto e = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        ctx.set_lod_group(e, 4, {ponko::lod_level{0.0f, 0, {ponko::lod_renderer_of(ponko::mesh_none)}, false, {}}});
        ctx.set_streamed_lod(e, {"models/house.glb"});
        throws([] { ponko::detail::check(ponko_ctx_set_streamed_lod(nullptr, 0, nullptr, 0)); });
    });
}

static void handle_lifecycle() {
    ponko::game("handles", 64, 64).run_headless(0, [](ponko::ctx& ctx) {
        auto before = ctx.live_counts();
        const std::uint8_t px[4] = {255, 255, 255, 255};
        auto t = ctx.create_texture(1, 1, px, sizeof px);
        auto m = ctx.create_material(ponko::material_of(ponko::colors::white));
        auto mesh = ctx.create_mesh(ponko::mesh_data::cube(1), m);
        auto target = ctx.create_render_target(8, 8);
        CHECK(ctx.is_live(t) && ctx.is_live(m) && ctx.is_live(mesh) && ctx.is_live(target));
        CHECK(ctx.live_counts().textures == before.textures + 2 && ctx.live_counts().render_targets == 1);
        ctx.free(t);
        ctx.free(m);
        ctx.free(mesh);
        ctx.free(target);
        ctx.free(t);  // again: nothing
        CHECK(!ctx.is_live(t) && !ctx.is_live(m) && !ctx.is_live(mesh) && !ctx.is_live(target));
        CHECK(!ctx.is_mesh_live(mesh));
        auto again = ctx.create_texture(1, 1, px, sizeof px);
        CHECK(again.id != t.id && ctx.is_live(again));
        ctx.free(again);
        CHECK(!ctx.is_live(ponko::none<ponko::texture>()) && !ctx.is_live(ponko::mesh_none));
        CHECK(ponko::none<ponko::mesh>().id == ponko::mesh_none.id);
        CHECK(ctx.is_live(ponko::font{}));  // the built-in font
        ctx.free(ponko::font{});
        CHECK(ctx.is_live(ponko::font{}));
        auto after = ctx.live_counts();
        CHECK(after.textures == before.textures && after.meshes == before.meshes && after.materials == before.materials);
        throws([] { ponko::detail::check(ponko_ctx_handle_free(nullptr, PONKO_HANDLE_MESH, 0)); });

        // Asset accounting: counts and bytes by class, each handle's age and owner.
        const auto textures = ctx.asset_count(ponko::asset_class::texture);
        auto pixel = ctx.create_texture(1, 1, px, sizeof px);
        CHECK(ctx.asset_count(ponko::asset_class::texture).live == textures.live + 1);
        CHECK(ctx.asset_count(ponko::asset_class::texture).bytes == textures.bytes + 4);
        ponko::asset_record oldest{};
        CHECK(ctx.asset_handles_into(ponko::asset_class::texture, &oldest, 1) == textures.live + 1);
        bool listed = false;
        for (const auto& r : ctx.asset_handles(ponko::asset_class::texture)) {
            if (r.id == pixel.id) listed = r.owner == static_cast<std::uint32_t>(ponko::asset_owner::code) && r.bytes == 4;
        }
        CHECK(listed);
        CHECK(ctx.asset_owner_name(ponko::asset_class::texture, pixel.id).empty());
        ctx.free(pixel);
        auto house = ctx.load_mesh("models/house.glb");
        CHECK(ctx.asset_owner_name(ponko::asset_class::mesh, house.id) == "models/house.glb");
        CHECK(!ctx.mesh_part(house, "no such part"));
        ctx.add_asset_source(ponko::memory_source("materials")
            .with("stone.json", std::string(R"({"format":"ponko-material","version":1,"roughness":0.3,"metalic":1})"))
            .with("plain.json", std::string(R"({"format":"ponko-material","version":1})")));
        auto stone = ctx.load_material("stone.json");
        CHECK(ctx.is_live(stone) && ctx.load_material("stone.json").id == stone.id);
        CHECK(ctx.material_problems("stone.json").find("metallic") != std::string::npos);
        CHECK(ctx.is_live(ctx.load_sprite_material("plain.json")) && ctx.material_problems("plain.json").empty());
        CHECK(ctx.unload_mesh("models/house.glb") && !ctx.is_live(house));
        CHECK(!ctx.unload_mesh("models/house.glb"));
        throws([&] { ctx.asset_count(static_cast<ponko::asset_class>(99)); });
    });
}

// A terrain tile saved, then loaded: the rebuild makes its ground again
// from the tile's saved corner; one that throws stops the game.
static void terrain_rebuild() {
    int calls = 0;
    bool solid = false;
    auto rebuild = [&calls](const ponko::loaded_world& world, ponko::entity tile) -> std::optional<ponko::collision_mesh_data> {
        ++calls;
        CHECK(!world.get<ponko::collider_focus>(tile));
        if (world.get<ponko::transform3d>(tile)->position.x != -10) return std::nullopt;
        return ponko::collision_mesh_data::heightfield(std::vector<float>(9, 2.0f), 20);
    };
    ponko::game("tiles", 1, 1)
        .data_dir("ponko-cpp-terrain")
        .physics3d({0, 0, 0})
        .sim_system([&solid](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 1) return;
            auto hit = ctx.cast_ray3d({0, 10, 0}, {0, -1, 0}, 20);
            solid = hit && std::fabs(hit->point.y - 2) < 0.01f;
        })
        .run_headless(3, [&](ponko::ctx& ctx) {
            auto mesh = ctx.add_collision_mesh(ponko::collision_mesh_data::heightfield(std::vector<float>(9, 2.0f), 20));
            auto world = ctx.world();
            world.spawn(ponko::transform3d_at({-10, 0, -10}), ponko::solid_terrain(mesh));
            world.spawn(ponko::focus_colliders(1, 2));  // its type is known before the load
            ctx.save_world("tiles");
            ctx.set_terrain_rebuild(rebuild);
            ctx.clear_terrain_rebuild();
            ctx.load_world("tiles");
            CHECK(calls == 0);
            ctx.set_terrain_rebuild(rebuild);
            ctx.load_world("tiles");
            ctx.delete_world("tiles");
        });
    CHECK(calls == 1 && solid);
    // An exception in the rebuild comes out of run_headless.
    throws([] {
        ponko::game("tiles", 1, 1).data_dir("ponko-cpp-terrain").physics3d({0, 0, 0}).run_headless(1, [](ponko::ctx& ctx) {
            auto mesh = ctx.add_collision_mesh(ponko::collision_mesh_data::heightfield(std::vector<float>(9, 2.0f), 20));
            ctx.world().spawn(ponko::transform3d_at({0, 0, 0}), ponko::solid_terrain(mesh));
            ctx.save_world("tiles");
            ctx.set_terrain_rebuild([](const ponko::loaded_world&, ponko::entity) -> std::optional<ponko::collision_mesh_data> {
                throw std::runtime_error("no heights");
            });
            ctx.load_world("tiles");
            ctx.delete_world("tiles");
        });
    });
}

static void streamed_worlds() {
    // Far ground, cut where a tile is shown.
    ponko::game("far", 64, 64).run_headless(0, [](ponko::ctx& ctx) {
        auto ground = ctx.default_material();
        ponko::far_terrain far(std::vector<float>(129 * 129, 1.0f), 129, {-1024, -1024}, 16, 128, ground);
        far.update(ctx);
        CHECK(far.mesh_count() == 4 && !far.is_cut({0, 0}));
        far.cut({0, 0});
        far.update(ctx);
        CHECK(far.is_cut({0, 0}) && far.mesh_count() == 4);
        far.uncut({0, 0});
        CHECK(!far.is_cut({0, 0}));
        far.clear(ctx);
        CHECK(far.mesh_count() == 0);
    });
    throws([] { ponko::far_terrain(std::vector<float>(16, 0.0f), 4, {5, 0}, 10, 10, ponko::material{}); });
    // A large terrain: heights from a function on worker threads, settled
    // around an eye, then queried, shifted and cleared.
    ponko::game("large", 640, 360).run_headless(0, [](ponko::ctx& ctx) {
        auto desc = ponko::large_terrain_of({-4096, -4096}, 8192, 6);
        desc.resolution = 17;
        desc.max_uploads = 64;
        std::atomic<int> calls{0};
        auto height = [](double x, double z) { return float(std::sin(x * 0.01) * 30 + std::cos(z * 0.013) * 20); };
        ponko::large_terrain terrain(desc, ctx.default_material(),
            [&](const ponko::terrain_region& r, float* out, std::size_t count) {
                calls++;
                for (std::size_t k = 0; k < count; k++) {
                    out[k] = height(r.corner_x + double(k % r.count) * r.spacing, r.corner_z + double(k / r.count) * r.spacing);
                }
            });
        CHECK(!terrain.height_at(0, 0));
        for (int i = 0; i < 60000 && !terrain.is_settled(); i++) {  // at most a minute
            terrain.update(ctx, {100, 80, 100});
            std::this_thread::sleep_for(std::chrono::milliseconds(1));
        }
        CHECK(terrain.is_settled() && calls > 0);
        auto stats = terrain.stats();
        CHECK(stats.drawn > 0 && stats.finest_level == 5 && stats.gpu_bytes > 0);
        auto h = terrain.height_at(96, 112);
        CHECK(h && std::fabs(*h - height(96, 112)) < 1e-3f && terrain.normal_at(96, 112)->y > 0);
        auto tile = terrain.finest_tile(96, 112);
        CHECK(tile && tile->level == 5 && tile->size == 256 && tile->count == 17 * 17);
        terrain.set_offset(ctx, {1000, 0, 0});
        CHECK(terrain.height_at(-904, 112) == h);
        terrain.clear(ctx);
        CHECK(terrain.stats().loaded == 0);
        // The next level's ground takes the place of one that is still building: its function isn't
        // called once the new one is there.
        auto alive = std::make_shared<std::atomic<bool>>(true);
        std::atomic<int> late{0};
        ponko::large_terrain next(desc, ctx.default_material(), [alive, &late](const ponko::terrain_region&, float* out, std::size_t count) {
            const std::shared_ptr<std::atomic<bool>> mine = alive;
            std::this_thread::sleep_for(std::chrono::milliseconds(2));
            if (!*mine) late++;
            std::fill(out, out + count, 0.0f);
        });
        next.update(ctx, {100, 80, 100});
        next = ponko::large_terrain(desc, ctx.default_material(), [](const ponko::terrain_region&, float* out, std::size_t count) { std::fill(out, out + count, 5.0f); });
        *alive = false;
        std::this_thread::sleep_for(std::chrono::milliseconds(20));
        CHECK(late == 0);
        for (int i = 0; i < 60000 && !next.is_settled(); i++) {
            next.update(ctx, {100, 80, 100});
            std::this_thread::sleep_for(std::chrono::milliseconds(1));
        }
        CHECK(next.height_at(96, 112) == 5.0f);
    });
    throws([] {
        auto desc = ponko::large_terrain_of({0, 0}, 1000, 4);
        desc.resolution = 20;
        ponko::large_terrain(desc, ponko::material{}, [](const ponko::terrain_region&, float*, std::size_t) {});
    });
    throws([] { ponko::collision_mesh_data::heightfield(std::vector<float>(8, 0.0f), 4); });
    throws([] { ponko::collision_mesh_data::convex_hull({{0, 0, 0}, {1, 0, 0}, {0, 1, 0}}); });
    // A ball on terrain built on another thread; a far wall that comes in
    // once the focus walks to it.
    ponko::entity ball = 0, high_ball = 0, wall = 0, focus = 0, ground = 0;
    bool wall_at_start = true, wall_later = false;
    auto w = ponko::game("t", 1, 1)
        .physics3d({0, -9.81f, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 0) {
                wall_at_start = ctx.is_collider_active(wall);
                ctx.world().set(focus, ponko::transform3d_at({290, 0, 0}));
            } else if (ctx.sim_tick() == 1) {
                wall_later = ctx.is_collider_active(wall);
            }
        })
        .run_headless(120, [&](ponko::ctx& ctx) {
            ctx.stream_colliders(8);
            auto data = std::async(std::launch::async, [] {
                return ponko::collision_mesh_data::heightfield(std::vector<float>(9, 2.0f), 20);
            });
            auto mesh = ctx.add_collision_mesh(data.get());
            auto world = ctx.world();
            ground = world.spawn(ponko::transform3d_at({-10, 0, -10}), ponko::solid_terrain(mesh));
            ball = world.spawn(ponko::transform3d_at({0, 4, 0}), ponko::dynamic_body3d(), ponko::sphere_collider(0.5f));
            // The same ground twice as high, scaled where it is used.
            world.spawn(ponko::transform3d_at({-10, 0, 20}), ponko::fixed_body3d(), ponko::scaled_mesh_collider(mesh, {1, 2, 1}));
            high_ball = world.spawn(ponko::transform3d_at({0, 8, 30}), ponko::dynamic_body3d(), ponko::sphere_collider(0.5f));
            wall = world.spawn(ponko::transform3d_at({300, 0, 0}), ponko::fixed_body3d(), ponko::box_collider({1, 1, 1}));
            focus = world.spawn(ponko::transform3d_at({0, 0, 0}), ponko::focus_colliders(50, 80));
        });
    CHECK(std::fabs(w.get<ponko::transform3d>(ball).position.y - 2.5f) < 0.05f);
    CHECK(std::fabs(w.get<ponko::transform3d>(high_ball).position.y - 4.5f) < 0.05f);
    CHECK(!wall_at_start && wall_later);
    CHECK(w.get<ponko::terrain_collider>(ground).friction == 0.5f);
    CHECK(w.get<ponko::collider_focus>(focus).keep_radius == 80);
}

static void lod_groups() {
    float fov = 60 * 3.14159265f / 180;
    CHECK(std::abs(ponko::lod_screen_height_at(2, 10, fov) - 0.1732f) < 1e-3f);
    CHECK(std::abs(ponko::lod_distance_at(2, 0.1732f, fov) - 10) < 0.01f);
    ponko::game("lod", 64, 64).run_headless(0, [](ponko::ctx& ctx) {
        auto white = ctx.default_material();
        auto high = ctx.create_mesh(ponko::mesh_data::cube(1), white);
        auto low = ctx.create_mesh(ponko::mesh_data::cube(2), white);
        auto e = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        ponko::lod_level a{0.5f, 0, {ponko::lod_renderer_of(high)}, false, {}};
        ponko::lod_level b{0.1f, 0, {ponko::lod_renderer_of(low)}, true, {}};
        ctx.set_lod_group(e, 2, {a, b});
        auto at = [&](float d) {
            auto cam = ctx.camera3d();
            cam.position = {0, 0, d};
            ctx.set_camera3d(cam);
            ctx.camera3d_look_at({0, 0, 0});
            return ctx.lod_pick_of(e);
        };
        CHECK(at(1).kind == 1 && at(1).level == 0);
        CHECK(at(5).kind == 1 && at(5).level == 1);
        CHECK(at(100).kind == 0);
        ctx.set_lod({20, true});
        CHECK(at(5).level == 0 && ctx.lod().bias == 20);
        throws([&] { ctx.set_lod({-1, true}); });
        throws([&] { ctx.lod_pick_of(ctx.world().spawn(ponko::transform3d_at({0, 0, 0}))); });
    });
}

static void skeletons() {
    ponko::game("skeletons", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto arm = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        ponko::joint base{"base"}, tip{"tip", 0, ponko::transform3d_at({0, 1, 0})};
        ctx.set_skeleton(arm, {base, tip});
        CHECK(ctx.joint_count(arm) == 2);
        CHECK(ctx.find_joint(arm, "tip") == std::optional<std::size_t>(1));
        CHECK(!ctx.find_joint(arm, "tail"));
        // Bend the base a quarter turn: the tip swings from +Y to -X.
        auto pose = ctx.joint_pose(arm, 0);
        pose.rotation = ponko::quat_from_rotation_z(1.5707963f);
        ctx.set_joint_pose(arm, 0, pose);
        auto m = ctx.joint_matrix(arm, 1);
        CHECK(std::fabs(m[12] + 1) < 1e-5f && std::fabs(m[13]) < 1e-5f);
        ctx.reset_pose(arm);
        CHECK(std::fabs(ctx.joint_matrix(arm, 1)[13] - 1) < 1e-6f);
        throws([&] { ctx.joint_pose(arm, 2); });
        throws([&] { ctx.set_skeleton(arm, {ponko::joint{"loop", 0}}); });

        // A post: corners above the middle follow the tip.
        auto post = ponko::mesh_data::cube(0.2f);
        std::vector<std::array<std::uint16_t, 4>> joints;
        std::vector<std::array<float, 4>> weights;
        auto view = post.view();
        for (std::size_t i = 0; i < view.vertex_count; ++i) {
            joints.push_back({std::uint16_t(view.positions[i].y > 0 ? 1 : 0), 0, 0, 0});
            weights.push_back({1, 0, 0, 0});
        }
        post.set_skin(joints, weights);
        auto material = ctx.default_material();
        auto mesh = ctx.create_skinned_mesh(post, material, arm);
        ctx.world().spawn(ponko::model_of(mesh));
        auto hat = ctx.world().spawn(ponko::model_of(mesh));
        ctx.set_skin_of(hat, arm);
        auto cup = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        ctx.attach_to_joint(cup, arm, 1, ponko::transform3d_at({0, 0.1f, 0}));
        throws([&] { ctx.create_skinned_mesh(ponko::mesh_data::cube(1), material, arm); });
        joints.assign(joints.size(), {7, 0, 0, 0});
        post.set_skin(joints, weights);
        throws([&] { ctx.create_skinned_mesh(post, material, arm); });
        throws([&] { post.set_skin({{0, 0, 0, 0}}, {{1, 0, 0, 0}}); });
        throws([&] { ctx.create_skinned_mesh(post, material, cup); });
        throws([&] { ctx.load_clip("no/such.glb", "walk"); });
    });
}

static void morph_targets() {
    ponko::game("morph targets", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        // Two targets on a plane: one dents the whole sheet, one tips a corner.
        auto sheet = ponko::mesh_data::plane(1.0);
        ponko::morph_target dent{"dent", std::vector<ponko::vec3>(4, {0, 0, -0.7f}), {}};
        sheet.add_morph_target(dent);
        ponko::morph_target tip{"tip", std::vector<ponko::vec3>(4), {}}; // normals stay flat
        tip.positions[0] = {0, 0.4f, 0};
        sheet.add_morph_target(tip);
        sheet.add_morph_frame(0, 1, 0.5f);
        sheet.add_morph_frame(0, 0, 1.0f);
        throws([&] { sheet.add_morph_frame(0, 0, 1.0f); });
        throws([&] { sheet.add_morph_target(ponko::morph_target{"short", std::vector<ponko::vec3>(3), {}}); });

        auto mesh = ctx.create_mesh(sheet, ctx.default_material());
        CHECK(ctx.morph_target(mesh, "dent") == std::optional<std::size_t>(0));
        CHECK(ctx.morph_target(mesh, "tip") == std::optional<std::size_t>(1));
        CHECK(!ctx.morph_target(mesh, "sag"));

        auto e = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}), ponko::model_of(mesh));
        CHECK(!ctx.morph_weight(e, 0)); // no weights: its mesh's defaults show
        ctx.set_morph_weight(e, 0, 0.5f);
        ctx.set_morph_weight(e, 1, 1.0f);
        CHECK(ctx.morph_weight(e, 0) == std::optional(0.5f));
        CHECK(ctx.morph_weight(e, 1) == std::optional(1.0f));
        CHECK(ctx.morph_weight(e, 2) == std::optional(0.0f));
        ctx.set_skeleton(e, {});
        ponko::clip face("face");
        face.set_morph_track("dent", {0, 2}, {0, 1});
        CHECK(face.duration() == 2);
        ctx.sample_clip(face, e, 1);
        CHECK(ctx.morph_weight(e, 0) == std::optional(0.5f));
        CHECK(ctx.morph_weight(e, 1) == std::optional(1.0f));
        throws([&] { face.set_morph_track("dent", {0, 1}, {0}); });
        ctx.write_animated_morphs();
        ctx.clear_morph_weights(e);
        CHECK(!ctx.morph_weight(e, 0));
        throws([&] { ctx.set_morph_weight(12345, 0, 0.5f); }); // no such entity
    });
}

static void sound3d() {
    ponko::game("sound3d", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        float samples[64] = {};
        auto hum = ctx.create_sound(44100, samples, 64);
        auto music = ctx.audio_bus("music");
        CHECK(music.index == ctx.audio_bus("music").index);
        CHECK(music.index != ponko::audio_bus{}.index);
        ctx.set_audio_bus_volume(music, 0.5f);
        ctx.mute_audio_bus(music, true);
        auto settings = ponko::audio_settings3d_defaults();
        CHECK(settings.max_distance == 100.0f && settings.doppler == 1.0f);
        settings.rolloff = PONKO_ROLLOFF_LINEAR;
        settings.bus = music;
        auto e = ctx.world().spawn(ponko::transform3d_at({4, 0, 0}));
        ctx.set_audio_source3d(e, hum, settings);
        ctx.remove_audio_source3d(e);
        auto voice = ctx.play_sound_at(hum, {-4, 0, 0}, settings);
        ctx.set_sound_effects(voice, {800.0f, 0.3f});
        ctx.set_audio_listener(ponko::audio_listener3d{{7, 2, 3}, {0, 0, 0, 1}});
        CHECK(ctx.audio_listener().position.x == 7.0f);
        ctx.set_audio_listener(std::nullopt);
        CHECK(ctx.audio_listener().position.x != 7.0f);
        throws([&] { ctx.load_stream("missing.ogg"); });
    });
}

// Writes the two-joint skin with the clip "rise" to the temp folder.
static std::filesystem::path write_rise_gltf(const char* name) {
    const auto file = std::filesystem::temp_directory_path() / name;
    std::ofstream(file) << R"({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "root", "children": [1]}, {"name": "arm", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 2}}]}],
        "skins": [{"joints": [0, 1]}],
        "animations": [{"name": "rise", "samplers": [{"input": 0, "output": 1}],
            "channels": [{"sampler": 0, "target": {"node": 1, "path": "translation"}}]}],
        "buffers": [{"byteLength": 68, "uri": "data:application/octet-stream;base64,AAAAAAAAgD8AAAAAAAAAAAAAAAAAAAAAAAAAQAAAAAAAAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAACAPwAAAAA="}],
        "bufferViews": [{"buffer": 0, "byteLength": 8}, {"buffer": 0, "byteOffset": 8, "byteLength": 24},
            {"buffer": 0, "byteOffset": 32, "byteLength": 36}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
            {"bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}]})";
    return file;
}

// A two-joint skin with one clip, "rise": the arm goes up 2 over 1 second.
static void animators() {
    const auto file = write_rise_gltf("ponko-cpp-rise.gltf");
    const std::string path = file.string();
    ponko::game("animators", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto rise = ctx.load_clip(path.c_str(), "rise");
        CHECK(rise.duration() == 1.0f);
        ponko::animation_graph_builder b;
        auto speed = b.add_float();
        auto still = b.add_state(ponko::motion::of(rise), 0);
        auto up = b.add_state(ponko::motion::of(rise), 1, std::nullopt, false);
        b.add_event(up, 0.5f, "half");
        auto go = b.add_transition(still, up, 0);
        b.add_condition(go, PONKO_CONDITION_GREATER, speed, 0.5f);
        auto tree = ponko::motion::blend1d(speed);
        tree.add(0, ponko::motion::of(rise)).add(1, ponko::motion::of(rise), 2);
        b.add_state(std::move(tree));
        auto graph = b.build(still);
        throws([&] { ponko::animation_graph_builder bad; bad.build(3); });

        auto e = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        throws([&] { ctx.set_animator(e, graph); }); // no skeleton yet
        ctx.load_skeleton(e, path.c_str());
        ctx.set_animator(e, graph);
        ctx.animator_set_manual(e, true);
        auto arm = *ctx.find_joint(e, "arm");
        ctx.animator_update(e, 0.1f);
        CHECK(ctx.animator_state(e) == still);
        ctx.animator_set_float(e, speed, 1);
        ctx.animator_update(e, 0.0f); // takes the transition
        CHECK(ctx.animator_state(e) == up);
        ctx.animator_update(e, 0.75f);
        CHECK(std::fabs(ctx.joint_pose(e, arm).position.y - 1.5f) < 1e-4f);
        CHECK(ctx.animator_normalized_time(e) == 0.75f);
        CHECK(ctx.animator_normalized_time_f64(e) == 0.75);
        CHECK(ctx.animator_next_event(e) == std::optional<std::string>("half"));
        CHECK(!ctx.animator_next_event(e));
        throws_invalid([&] { ctx.animator_set_bool(e, speed, true); }, "not a bool"); // speed is a float
        throws_invalid([&] { ctx.animator_crossfade(e, 7, 0.1f); }, "no such animation state");
        throws_invalid([&] { ctx.animator_crossfade(e, still, -1.0f); }, "duration");
        ctx.animator_play(e, still);
        ctx.animator_update(e, 0.0f);
        CHECK(ctx.animator_state(e) == still);

        ctx.animator_set_float(e, speed, 0); // the base stays still
        ponko::animation_graph_builder lb;
        lb.add_state(ponko::motion::of(rise), 1, std::nullopt, false);
        auto overlay = lb.build(0);
        auto layer = ctx.animator_add_layer(e, overlay, ponko::layer_blend::override_pose, "arm");
        CHECK(layer == 0);
        ctx.animator_set_layer_weight(e, layer, 0.5f);
        ctx.animator_update(e, 0.5f); // layer: y = 1, base: y = 0
        CHECK(std::fabs(ctx.joint_pose(e, arm).position.y - 0.5f) < 1e-4f);
        throws([&] { ctx.animator_set_layer_weight(e, 1, 1); });
        throws([&] { ctx.animator_add_layer(e, overlay, ponko::layer_blend::additive, "tail"); });
        ctx.animator_set_root_motion(e, ponko::root_motion::extract, arm);
        ctx.animator_update(e, 0.1f);
        auto [moved, turned] = ctx.animator_root_motion(e);
        CHECK(moved.x == 0 && moved.z == 0 && turned.w == 1); // rising isn't horizontal
    });
    std::filesystem::remove(file);
}

// Crowds: "rise" baked on a two-joint skeleton, a skinned post as the level,
// characters made, counted, replaced, rejected and freed.
static void crowds() {
    const auto file = write_rise_gltf("ponko-cpp-crowd.gltf");
    const std::string path = file.string();
    ponko::game("crowds", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto rise = ctx.load_clip(path.c_str(), "rise");
        auto figure = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        ctx.set_skeleton(figure, {ponko::joint{"root"}, ponko::joint{"arm", 0, ponko::transform3d_at({0, 1, 0})}});
        auto post = ponko::mesh_data::cube(0.2f);
        std::vector<std::array<std::uint16_t, 4>> joints;
        std::vector<std::array<float, 4>> weights;
        auto view = post.view();
        for (std::size_t i = 0; i < view.vertex_count; ++i) {
            joints.push_back({std::uint16_t(view.positions[i].y > 0 ? 1 : 0), 0, 0, 0});
            weights.push_back({1, 0, 0, 0});
        }
        post.set_skin(joints, weights);
        auto mesh = ctx.create_skinned_mesh(post, ctx.default_material(), figure);
        auto animation = ctx.bake_crowd_animation(figure, {ponko::crowd_clip_of(rise)});
        CHECK(animation.clip("rise") == std::optional<std::uint16_t>(0));
        CHECK(!animation.clip("walk"));
        throws([&] { ctx.bake_crowd_animation(figure, {ponko::crowd_clip_of(rise)}, 0); });
        std::vector<ponko::crowd_instance> people;
        for (int i = 0; i < 4; ++i) people.push_back(ponko::crowd_instance_at({float(i), 0, 0}));
        people[1].time = 0.5f;
        const float far = std::numeric_limits<float>::infinity();
        auto crowd = ctx.create_crowd(animation, {{mesh, 0, far, true, true, 4}}, people);
        CHECK(ctx.crowd_len(crowd) == std::optional<std::size_t>(4));
        throws([&] { ctx.create_crowd(animation, {{mesh, 0, far, true, true, 5}}, people); });
        // Two levels crossfading over the near one's last 5 m; a fade wider than the band, or one fade
        // short, is refused.
        auto faded = ctx.create_crowd(animation, {{mesh, 0, 30, true, true, 4}, {mesh, 30, far, true, true, 1}},
                                      {5, 0}, people);
        CHECK(ctx.crowd_len(faded) == std::optional<std::size_t>(4));
        ctx.free_crowd(faded);
        throws_invalid([&] { ctx.create_crowd(animation, {{mesh, 0, 30, true, true, 4}}, {31}, people); }, "fade");
        throws([&] { ctx.create_crowd(animation, {{mesh, 0, 30, true, true, 4}}, {}, people); });
        people[3].clip = 2;
        throws([&] { ctx.update_crowd(crowd, people); });
        CHECK(ctx.crowd_len(crowd) == std::optional<std::size_t>(4));
        people.pop_back();
        ctx.update_crowd(crowd, people);
        CHECK(ctx.crowd_len(crowd) == std::optional<std::size_t>(3));
        ctx.free_crowd(crowd);
        CHECK(!ctx.crowd_len(crowd));
        throws([&] { ctx.update_crowd(crowd, people); });
        ctx.free_crowd(crowd);
    });
    std::filesystem::remove(file);
}

// A ball on a 1 m ball joint below a fixed anchor swings but stays 1 m away.
static void physics_queries2d() {
    // The 2D queries with the Rust rules (as tests/physics2d_queries.rs).
    constexpr std::uint32_t walls = 1u << 1, terrain = 1u << 2;
    ponko::entity wall = 0, sensor = 0, post = 0;
    ponko::collision_groups read{};
    bool asked = false;
    ponko::game("t", 1, 1)
        .physics({0, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 1) return;
            asked = true;
            const auto near = [](float a, float b) { return std::fabs(a - b) < 1e-3f; };
            // A long direction is normalized; the wall's face is at x = 90.
            auto hit = ctx.cast_ray({0, 0}, {5, 0}, 1000, ponko::filter2d{});
            CHECK(hit && ponko::bits(hit->entity) == wall && near(hit->distance, 90));
            auto terrain_only = ponko::filter2d{}.groups(ponko::groups(~0u, terrain));
            hit = ctx.cast_ray_filtered({0, 0}, {1, 0}, 1000, terrain_only);
            CHECK(hit && ponko::bits(hit->entity) == post);
            CHECK(!ctx.cast_ray({0, 0}, {0, 0}, 1000, ponko::filter2d{}));
            std::vector<ponko::ray_hit> hits;
            ctx.cast_ray_all({0, 0}, {1, 0}, 1000, hits);
            CHECK(hits.size() == 2 && ponko::bits(hits[0].entity) == wall && ponko::bits(hits[1].entity) == post);
            ctx.cast_ray_all({0, 0}, {1, 0}, 1000, hits, ponko::filter2d{}.exclude(wall));
            CHECK(hits.size() == 1 && ponko::bits(hits[0].entity) == post);
            auto swept = ctx.cast_circle({0, 0}, 10, {1, 0}, 1000);
            CHECK(swept && near(swept->distance, 80));
            swept = ctx.cast_box({0, 0}, {20, 20}, 0, {1, 0}, 1000);
            CHECK(swept && near(swept->distance, 80));
            swept = ctx.cast_capsule({0, 0}, 30, 5, {1, 0}, 1000);
            CHECK(swept && near(swept->distance, 85));
            std::vector<PonkoEntity> found;
            ctx.overlap_point({0, 100}, found);
            CHECK(found.empty());
            ctx.overlap_point({0, 100}, found, ponko::filter2d{}.with_sensors());
            CHECK(found.size() == 1 && ponko::bits(found[0]) == sensor);
            ctx.overlap_circle({200, 0}, 95, found);
            CHECK(found.size() == 2);
            ctx.overlap_ball({200, 0}, 95, terrain_only, found);
            CHECK(found.size() == 1 && ponko::bits(found[0]) == post);
            ctx.overlap_box({0, 50}, {120, 4}, 1.5707964f, found, ponko::filter2d{}.with_sensors());
            CHECK(found.size() == 1 && ponko::bits(found[0]) == sensor);
            ctx.overlap_capsule({300, 0}, 14, 2, found);
            CHECK(found.size() == 1 && ponko::bits(found[0]) == post);
            auto closest = ctx.closest_point({0, 0}, 500);
            CHECK(closest && ponko::bits(closest->entity) == wall && near(closest->distance, 90) && !closest->inside);
            std::vector<ponko::penetration2d> pushes;
            ctx.penetrations(ponko::circle_collider(10), {86, 0}, 0, pushes);
            CHECK(pushes.size() == 1 && near(pushes[0].depth, 6) && near(pushes[0].normal.x, -1));
        })
        .run_headless(2, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            wall = world.spawn(ponko::transform_at({100, 0}), ponko::fixed_body(), ponko::rect_collider({20, 200}));
            auto trigger = ponko::circle_collider(10);
            trigger.sensor = true;
            sensor = world.spawn(ponko::transform_at({0, 100}), ponko::fixed_body(), trigger);
            post = world.spawn(ponko::transform_at({300, 0}), ponko::fixed_body(), ponko::circle_collider(10));
            world.set_collider_groups(wall, ponko::groups(walls, ~0u));
            world.set_collider_groups(post, ponko::groups(terrain, ~0u));
            read = world.collider_groups(post);
        });
    CHECK(asked);
    CHECK(read.memberships == terrain && read.filter == ~0u);
}

static void collision_layers() {
    // One table of names for bodies, characters and queries, in 2D and 3D.
    ponko::entity faller = 0, held = 0, wall = 0, solid = 0;
    bool asked = false;
    const ponko::world after = ponko::game("t", 1, 1)
        .physics({0, 980})
        .physics3d({0, -10, 0})
        .collision_layers({"player", "enemy", "wall"}, {{"enemy", "wall"}})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 60) {
                asked = true;
                CHECK(ctx.why_no_contact(faller, wall).find("\"enemy\" and \"wall\" pass through") != std::string::npos);
                auto hit = ctx.cast_ray({0, 0}, {0, 1}, 1000, ponko::filter2d{}.layers({"wall"}));
                CHECK(hit && ponko::bits(hit->entity) == wall);
                CHECK(!ctx.cast_ray({0, 0}, {0, 1}, 1000, ponko::filter2d{}.layers({"player"})));
                auto deep = ctx.cast_ray3d({0, 0, 0}, {0, -1, 0}, 100, ponko::filter3d{}.layers({"wall"}));
                CHECK(deep && ponko::bits(deep->entity) == solid);
                const auto world = ctx.world();
                CHECK(world.get<ponko::transform2d>(faller).position.y > 150);
                CHECK(world.get<ponko::transform2d>(held).position.y < 90);
                ctx.set_layers_touch("player", "wall", false);
                throws([&] { ctx.set_layers_touch("playr", "wall", false); });
            }
        })
        .run_headless(120, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            wall = world.spawn(ponko::transform_at({0, 100}), ponko::rect_collider({400, 20}));
            world.set_collider_layer(wall, "wall");
            faller = world.spawn(ponko::transform_at({-50, 0}), ponko::dynamic_body(), ponko::circle_collider(5));
            world.set_collider_layer(faller, "enemy");
            held = world.spawn(ponko::transform_at({50, 0}), ponko::dynamic_body(), ponko::circle_collider(5));
            world.set_collider_layer(held, "player");
            auto floor = ponko::box_collider({10, 1, 10});
            floor.groups = ponko::collision_layer("wall");
            solid = world.spawn(ponko::transform3d_at({0, -5, 0}), floor);
            throws([&] { (void)ponko::collision_layer(""); });
        });
    CHECK(asked);
    CHECK(after.get<ponko::transform2d>(held).position.y > 150);
}

static void physics_queries3d() {
    // The 3D queries 2D also has, with the Rust rules (as tests/physics3d_queries.rs).
    constexpr std::uint32_t walls = 1u << 1, terrain = 1u << 2;
    ponko::entity wall = 0, sensor = 0, post = 0;
    bool asked = false;
    ponko::game("t", 1, 1)
        .physics3d({0, 0, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 1) return;
            asked = true;
            const auto near = [](float a, float b) { return std::fabs(a - b) < 1e-3f; };
            const auto none = ponko::quat_identity();
            // A long direction is normalized; the wall's -X face is at x = 9.
            auto hit = ctx.cast_box3d({0, 0, 0}, {2, 2, 2}, none, {5, 0, 0}, 100);
            CHECK(hit && ponko::bits(hit->entity) == wall && near(hit->distance, 8) && near(hit->normal.x, -1));
            // Turned 45° about Z, an edge leads: √2 from the center.
            hit = ctx.cast_box3d({0, 0, 0}, {2, 2, 2}, ponko::quat_from_rotation_z(0.78539816f), {1, 0, 0}, 100);
            CHECK(hit && std::fabs(hit->distance - (9 - std::sqrt(2.0f))) < 1e-3f);
            auto terrain_only = ponko::filter3d{}.groups(ponko::groups(~0u, terrain));
            hit = ctx.cast_box3d({0, 0, 0}, {2, 2, 2}, none, {1, 0, 0}, 100, terrain_only);
            CHECK(hit && ponko::bits(hit->entity) == post);
            CHECK(!ctx.cast_box3d({0, 0, 0}, {2, 2, 2}, none, {0, 0, 0}, 100));
            std::vector<PonkoEntity> found;
            ctx.overlap_point3d({0, 10, 0}, found);
            CHECK(found.empty());
            ctx.overlap_point3d({0, 10, 0}, found, ponko::filter3d{}.with_sensors());
            CHECK(found.size() == 1 && ponko::bits(found[0]) == sensor);
            auto closest = ctx.closest_point3d({0, 0, 0}, 100);
            CHECK(closest && ponko::bits(closest->entity) == wall && near(closest->distance, 9) && !closest->inside);
            closest = ctx.closest_point3d({10, 1, 0}, 100);
            CHECK(closest && closest->inside && closest->distance == 0);
            CHECK(!ctx.closest_point3d({0, 0, 0}, 5));
            std::vector<ponko::penetration3d> pushes;
            ctx.penetrations3d(ponko::sphere_collider(1), {8.4f, 0, 0}, none, pushes);
            CHECK(pushes.size() == 1 && near(pushes[0].depth, 0.4f) && near(pushes[0].normal.x, -1));
            ctx.penetrations3d(ponko::box_collider({2, 2, 2}), {8.4f, 0, 0}, none, pushes,
                               ponko::filter3d{}.exclude(wall));
            CHECK(pushes.empty());
        })
        .run_headless(2, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            auto wall_shape = ponko::box_collider({2, 20, 20});
            wall_shape.groups = ponko::groups(walls, ~0u);
            wall = world.spawn(ponko::transform3d_at({10, 0, 0}), ponko::fixed_body3d(), wall_shape);
            auto trigger = ponko::sphere_collider(1);
            trigger.sensor = true;
            sensor = world.spawn(ponko::transform3d_at({0, 10, 0}), ponko::fixed_body3d(), trigger);
            auto post_shape = ponko::sphere_collider(1);
            post_shape.groups = ponko::groups(terrain, ~0u);
            post = world.spawn(ponko::transform3d_at({30, 0, 0}), ponko::fixed_body3d(), post_shape);
        });
    CHECK(asked);
}

static void joints3d() {
    ponko::entity ball = 0, joint = 0;
    std::size_t joints_seen = 0;
    float reach = 0, lowest = 5;
    ponko::game("joints", 1, 1)
        .physics3d({0, -9.81f, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 10) joints_seen = ctx.joint_count();
            if (ctx.sim_tick() < 60) lowest = std::min(lowest, ctx.world().get<ponko::transform3d>(ball).position.y);
            if (ctx.sim_tick() == 60) {
                auto p = ctx.world().get<ponko::transform3d>(ball).position;
                reach = std::sqrt(p.x * p.x + (p.y - 5) * (p.y - 5) + p.z * p.z);
                ctx.world().despawn(joint);
            }
        }, "probe")
        .run_headless(70, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            auto anchor = world.spawn(ponko::transform3d_at({0, 5, 0}), ponko::fixed_body3d(), ponko::sphere_collider(0.1f));
            ball = world.spawn(ponko::transform3d_at({1, 5, 0}), ponko::with_dominance(ponko::dynamic_body3d(), 3),
                               ponko::sphere_collider(0.2f));
            auto j = ponko::with_anchors(ponko::ball_joint3d(anchor, ball), {0, 0, 0}, {-1, 0, 0}); // the anchor, seen from the ball
            joint = world.spawn(j);
            CHECK(world.get<ponko::joint3d>(joint).axes[ponko::joint_axis::linear_x].kind == PONKO_JOINT_LOCKED);
            CHECK(world.get<ponko::rigid_body3d>(ball).dominance == 3);
            auto bad = ponko::with_limits(ponko::hinge_joint3d(anchor, ball), ponko::joint_axis::angular_x, 1, -1);
            throws([&] { world.spawn(bad); });
            auto motor = ponko::with_drive(ponko::hinge_joint3d(anchor, ball), ponko::joint_axis::angular_x, ponko::velocity_drive(2, 10));
            CHECK(motor.drives[ponko::joint_axis::angular_x].enabled && motor.drives[3].target_velocity == 2);
        });
    CHECK(joints_seen == 1);
    CHECK(std::fabs(reach - 1) < 0.05f);
    CHECK(lowest < 4.1f); // it swung down to about 1 m below the anchor
}

// A leg of two 1 m bones bends so its foot lands on a reachable target.
static void inverse_kinematics() {
    auto g = ponko::game("ik", 1, 1);
    g.late_system([](ponko::ctx&) {}, "after animation");
    g.run_headless(0, [&](ponko::ctx& ctx) {
        auto leg = ctx.world().spawn(ponko::transform3d_at({5, 0, 0}));
        ctx.set_skeleton(leg, {ponko::joint{"hip"}, ponko::joint{"knee", 0, ponko::transform3d_at({0, -1, 0})},
                               ponko::joint{"foot", 1, ponko::transform3d_at({0, -1, 0})}});
        ctx.two_bone_ik(leg, 0, 1, 2, {5.5f, -1.5f, 0}, {0, 0, 1});
        auto foot = ctx.joint_matrix(leg, 2); // model space: the leg stands at x = 5
        CHECK(std::fabs(foot[12] - 0.5f) < 1e-3f && std::fabs(foot[13] + 1.5f) < 1e-3f);
        // The hip's -Y axis (down the leg) aims at a point in front.
        ctx.reset_pose(leg);
        ctx.look_at_joint(leg, 0, {0, -1, 0}, {5, 0, 3});
        auto knee = ctx.joint_matrix(leg, 1);
        CHECK(std::fabs(knee[14] - 1) < 1e-3f && std::fabs(knee[13]) < 1e-3f);
        ctx.draw_skeleton(leg, ponko::colors::white);
        throws([&] { ctx.two_bone_ik(leg, 0, 1, 9, {0, 0, 0}, {0, 0, 1}); });
    });
}

// A stick figure ragdolled 1 m up falls and is posed by its bodies; stopping removes them.
static void ragdolls() {
    ponko::entity figure = 0;
    float hips_y = 0, rest_y = 0;
    ponko::game("ragdolls", 1, 1)
        .physics3d({0, -9.81f, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 60) {
                hips_y = ctx.joint_pose(figure, 0).position.y;
                ctx.stop_ragdoll(figure, 0.5f);
                CHECK(ctx.ragdolled(figure) && ctx.ragdoll_blending(figure));
                CHECK(!ctx.ragdoll_body(figure, 0));
            }
        }, "probe")
        .run_headless(62, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            world.spawn(ponko::transform3d_at({0, -0.5f, 0}), ponko::fixed_body3d(), ponko::box_collider({20, 1, 20}));
            figure = world.spawn(ponko::transform3d_at({0, 1, 0}));
            ctx.set_skeleton(figure, {ponko::joint{"hips"}, ponko::joint{"spine", 0, ponko::transform3d_at({0, 0.6f, 0})},
                                      ponko::joint{"head", 1, ponko::transform3d_at({0, 0.4f, 0})}});
            rest_y = ctx.joint_pose(figure, 0).position.y;
            std::size_t before = world.size();
            ctx.start_ragdoll(figure, {ponko::ragdoll_bone("hips", 0.12f), ponko::ragdoll_bone("spine", 0.1f).swing(0.5f).twist(0.2f)});
            CHECK(world.size() == before + 3); // two bodies and a joint
            auto spine = ctx.find_joint(figure, "spine");
            auto body = ctx.ragdoll_body(figure, *spine);
            CHECK(body && ctx.apply_impulse3d(*body, {1, 0, 0}));
            CHECK(!ctx.ragdoll_body(figure, 2)); // the head has no body of its own
            CHECK(ctx.ragdolled(figure) && !ctx.ragdoll_blending(figure));
            throws([&] { ctx.start_ragdoll(figure, {ponko::ragdoll_bone("tail", 0.1f)}); });
        });
    CHECK(hips_y < rest_y - 0.3f); // it fell
}

// One-way platforms pass things up through, belts carry them, and a hook can ignore a pair.
static void contacts3d() {
    auto floor = [](ponko::world_view world, ponko::vec3 at, ponko::contact_modifier3d m) {
        return world.spawn(ponko::transform3d_at(at), ponko::fixed_body3d(), ponko::box_collider({20, 0.4f, 20}), m);
    };
    auto ball = [](ponko::world_view world, ponko::vec3 at, ponko::vec3 linear) {
        return world.spawn(ponko::transform3d_at(at), ponko::dynamic_body3d(), ponko::sphere_collider(0.25f),
                           ponko::velocity3d{linear, {0, 0, 0}});
    };
    ponko::entity from_below = 0, blocked = 0, carried = 0, ghost = 0, standing = 0;
    std::size_t hook_calls = 0;
    bool pair_ok = true;
    auto world = ponko::game("contacts", 1, 1).physics3d({0, -9.81f, 0}).run_headless(150, [&](ponko::ctx& ctx) {
        auto w = ctx.world();
        // A one-way platform: a ball thrown up from below comes up through it.
        auto up = ponko::one_way_modifier3d({0, 1, 0});
        CHECK(up.has_one_way && up.one_way_angle == 1.2f);
        floor(w, {0, 0, 0}, up);
        from_below = ball(w, {0, -1, 0}, {0, 8, 0});
        // An ordinary one blocks the same throw.
        floor(w, {30, 0, 0}, ponko::default_contact_modifier3d());
        blocked = ball(w, {30, -1, 0}, {0, 8, 0});
        // A belt carrying things along +X at 2 m/s.
        auto belt = ponko::conveyor_modifier3d({2, 0, 0});
        CHECK(belt.surface_velocity.x == 2);
        floor(w, {60, 0, 0}, belt);
        carried = ball(w, {60, 0.5f, 0}, {0, 0, 0});
        // A hook: only `ghost` is let through the hooked floor.
        auto hooked = floor(w, {90, 0, 0}, ponko::hook_modifier3d());
        ghost = ball(w, {90, 1, 0}, {0, 0, 0});
        standing = ball(w, {93, 1, 0}, {0, 0, 0});
        ctx.set_contact_hook3d([&, hooked](ponko::contact_pair3d& pair) {
            ++hook_calls;
            pair_ok = pair_ok && (pair.a() == hooked || pair.b() == hooked);
            auto count = pair.point_count();
            pair_ok = pair_ok && !pair.point(count + 5);
            pair.set_friction(0.5f);
            pair.set_restitution(0.25f);
            pair_ok = pair_ok && pair.friction() == 0.5f && pair.restitution() == 0.25f;
            if (count > 0) {
                pair_ok = pair_ok && std::abs(pair.normal().y) > 0.99f;
                auto p = pair.point(0);
                pair_ok = pair_ok && p.has_value();
                if (p && p->position.x < 91.5f) {
                    pair.ignore();
                    pair_ok = pair_ok && pair.point_count() == 0;
                }
            }
            pair.remove_point(count + 5);
            pair.set_surface_velocity({0, 0, 0});
            throws([&] { pair.set_friction(std::nanf("")); });
        });
    });
    float rest = 0.2f + 0.25f;
    CHECK(std::abs(world.get<ponko::transform3d>(from_below).position.y - rest) < 0.05f);
    CHECK(world.get<ponko::transform3d>(blocked).position.y < -0.3f);
    CHECK(world.get<ponko::transform3d>(carried).position.x > 61);
    CHECK(hook_calls > 0 && pair_ok);
    CHECK(world.get<ponko::transform3d>(ghost).position.y < -1);
    CHECK(world.get<ponko::transform3d>(standing).position.y > 0.3f);

    // A cleared hook leaves the hooked floor ordinary.
    std::size_t calls_after_clear = 0;
    ponko::entity ball_on_floor = 0;
    auto cleared = ponko::game("contacts cleared", 1, 1).physics3d({0, -9.81f, 0}).run_headless(100, [&](ponko::ctx& ctx) {
        auto w = ctx.world();
        floor(w, {0, 0, 0}, ponko::hook_modifier3d());
        ball_on_floor = ball(w, {0, 1, 0}, {0, 0, 0});
        ctx.set_contact_hook3d([&](ponko::contact_pair3d& pair) { ++calls_after_clear; pair.ignore(); });
        ctx.clear_contact_hook3d();
    });
    CHECK(calls_after_clear == 0 && cleared.get<ponko::transform3d>(ball_on_floor).position.y > 0.3f);

    // An exception in the hook never unwinds into the engine: the run ends and rethrows it.
    bool caught = false;
    try {
        ponko::game("contacts throwing", 1, 1).physics3d({0, -9.81f, 0}).run_headless(100, [&](ponko::ctx& ctx) {
            auto w = ctx.world();
            floor(w, {0, 0, 0}, ponko::hook_modifier3d());
            ball(w, {0, 1, 0}, {0, 0, 0});
            ctx.set_contact_hook3d([](ponko::contact_pair3d&) { throw std::runtime_error("boom"); });
        });
    } catch (const std::runtime_error& e) { caught = std::string(e.what()) == "boom"; }
    CHECK(caught);

    // The modifier is an ordinary component: read it back, and it is no query column.
    ponko::world plain;
    auto m = ponko::one_way_modifier3d({0, 1, 0});
    m.hook = true;
    auto e = plain.spawn(m);
    CHECK(plain.get<ponko::contact_modifier3d>(e).hook);
    m.one_way_angle = -1;
    throws([&] { plain.set(e, m); });
}

// A lobby client with no server behind it (the full flow runs against a real
// server in crates/ponko_ffi/tests/lobby.rs).
static void lobby_client() {
    throws([] { ponko::lobby::join("not an address"); });
    throws([] { ponko::lobby::join_web("127.0.0.1:9"); }); // not a ws:// URL
    CHECK(!ponko::lobby::join_web("ws://127.0.0.1:9").state().connected);
    auto lobby = ponko::lobby::join("127.0.0.1:9");
    lobby.poll();
    lobby.create_room(4); // waits for the server's answer
    lobby.join_room("KQ7X2M");
    lobby.leave_room();
    lobby.queue("duel", 2, 1500);
    lobby.cancel_queue();
    lobby.set_meta("mode=duel");
    throws([&] { lobby.relay(0, PONKO_LANE_RELIABLE, std::string("not in a room")); });
    throws([&] { lobby.disconnect(); });
    CHECK(!lobby.next_event());
    auto state = lobby.state();
    CHECK(!state.connected && state.me == 0 && !state.in_room);
    CHECK(lobby.members().empty());
    CHECK(lobby.room_meta().empty());
    ponko::lobby moved = std::move(lobby);
    CHECK(!moved.state().connected);
    // WebRTC endpoints through the lobby: member ids start at 1. The library
    // is built without the `webrtc` feature (the calls throw and say so) or
    // with it (CMake option PONKO_WEBRTC, which defines PONKO_WEBRTC: a client
    // that is not in a room still gets an endpoint, which waits for its
    // signaling). crates/ponko_ffi/tests/rtc.rs has the full flow.
    throws([&] { moved.rtc_join(0); });
    ponko::rtc_config rtc;
    rtc.stun_urls = "stun:127.0.0.1:3478";
    rtc.bind = "127.0.0.1:0";
#ifdef PONKO_WEBRTC
    {
        auto hosted = moved.rtc_host(4, rtc);
        CHECK(hosted.rtc_peer(1) == 0);
        auto joined = moved.rtc_join(1, rtc);
        CHECK(joined.rtc_peer(1) == 0);
    }
    rtc.relay_only = true;
    throws_invalid([&] { moved.rtc_host(4, rtc); }, "relay_only needs a TURN server");
    rtc.turn_servers.push_back({"turn:127.0.0.1:3478", "crab", "secret"});
    moved.rtc_host(4, rtc);
    rtc.host_address = "here";
    throws_invalid([&] { moved.rtc_host(4, rtc); }, "host_address is not an IP address");
    rtc.bind = "not an address";
    throws_invalid([&] { moved.rtc_host(4, rtc); }, "bind is not an address");
#else
    throws_invalid([&] { moved.rtc_host(4); }, "without the `webrtc` feature");
#endif
    auto pair = ponko::net_messages::loopback(2);
    CHECK(pair[0].rtc_peer(1) == 0);
}

// Two endpoints in memory: connect, then a reliable message and a broadcast.
static void messages() {
    throws([] { ponko::net_messages::steam_host(480, 0); });
    throws([] { ponko::net_messages::steam_join(480, 0); });
    throws([] { ponko::net_messages::steam_host(480, 2); }); // no Steam support/client in native test
    throws([] { ponko::net_messages::steam_sockets_host(480, ponko::steam_lobby_visibility::public_lobby, 0); });
    throws([] { ponko::net_messages::steam_sockets_host(480, ponko::steam_lobby_visibility::public_lobby, 2); });
    throws([] { ponko::steam_lobby::create(480, ponko::steam_lobby_visibility::private_lobby, 0); });
    throws([] { ponko::steam_lobby::create(480, ponko::steam_lobby_visibility::friends_only, 2); });
    throws([] { ponko::steam_lobby::join(480, 0); });
    auto peers = ponko::net_messages::loopback(2);
    auto& host = peers[0];
    auto& client = peers[1];
    std::vector<ponko::message_event> got;
    for (int i = 0; i < 3000 && got.size() < 4; i++) { // the handshake takes real time
        std::this_thread::sleep_for(std::chrono::milliseconds(1));
        host.poll();
        client.poll();
        while (auto e = host.next_event()) got.push_back(*e);
        while (auto e = client.next_event()) {
            if (e->kind == PONKO_MESSAGE_CONNECTED) {
                client.send(0, PONKO_LANE_RELIABLE, std::string("buy apple"));
                host.send_to_all(PONKO_LANE_UNRELIABLE, std::string("tick"));
            }
            got.push_back(*e);
        }
    }
    auto has = [&](PonkoMessageEventKind kind, const std::string& text) {
        for (auto& e : got)
            if (e.kind == kind && std::string(e.bytes.begin(), e.bytes.end()) == text) return true;
        return false;
    };
    CHECK(has(PONKO_MESSAGE_CONNECTED, ""));
    CHECK(has(PONKO_MESSAGE, "buy apple"));
    CHECK(has(PONKO_MESSAGE, "tick"));
    CHECK(host.stats().packets_sent > 0);
    throws([&] { client.send(0, PONKO_LANE_RELIABLE, nullptr, 2 * 1024 * 1024); });
    throws([] { ponko::net_messages::loopback(1); });
}

// A group sent to one spot: everybody gets a place, stands still, and nobody is on another's.
static void group_orders() {
    std::vector<ponko::entity> squad;
    std::uint64_t order = 0;
    int tick = 0;
    bool done = false;
    ponko::game("orders", 1, 1)
        .fixed_hz(60)
        .sim_system([&](ponko::ctx& ctx) {
            if (++tick == 1) CHECK(!ctx.order_done(order));
            if (tick < 600) return;
            done = ctx.order_done(order);
            for (auto a : squad)
                for (auto b : squad) {
                    if (a == b) continue;
                    auto p = ctx.world().get<ponko::transform3d>(a).position;
                    auto q = ctx.world().get<ponko::transform3d>(b).position;
                    CHECK(std::hypot(p.x - q.x, p.z - q.z) > 0.5f);
                }
        })
        .run_headless(600, [&](ponko::ctx& ctx) {
            ponko::nav_sources sources;
            sources.add_mesh(ponko::mesh_data::plane(20), ponko::transform3d_at({0, 0, 0}));
            ctx.bake_navmesh(sources);
            for (int i = 0; i < 6; ++i) {
                squad.push_back(ctx.world().spawn(ponko::transform3d_at({-6, 0, i * 0.9f})));
                ctx.set_nav_agent(squad.back());
            }
            CHECK(!ctx.order_move(squad, {200, 0, 0}));
            ponko::arrangement line;
            line.formation = PONKO_FORMATION_ROWS;
            line.columns = 3;
            line.facing = PonkoVec3{0, 0, 1};
            line.at_one_speed = true;
            order = ctx.order_move(squad, {4, 0, 2}, line).value();
        });
    CHECK(done);
}

// Eyes see up to a wall, and past it once it is a door that opened.
static void fog_of_war() {
    int tick = 0;
    ponko::game("fog", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            const bool near = ctx.fog_at(1, {3.5f, 3.5f}).visible;
            const auto behind = ctx.fog_at(1, {12.5f, 4.5f});
            if (++tick == 2) {
                CHECK(near && !behind.explored);
                CHECK(!ctx.fog_at(0, {3.5f, 3.5f}).visible);
                ctx.fog_set_wall(8, 4, false);
            }
            if (tick == 3) CHECK(behind.visible);
        })
        .run_headless(4, [&](ponko::ctx& ctx) {
            CHECK(ctx.fog_at(0, {1, 1}).visible);  // no fog yet
            std::vector<std::uint8_t> walls(16 * 8);
            for (std::size_t y = 0; y < 8; ++y) walls[y * 16 + 8] = 1;
            ctx.fog_start(16, 8, 1, {0, 0}, false, walls);
            const auto eyes = ctx.world().spawn(ponko::transform_at({4.5f, 4.5f}));
            ponko::sight sees;
            sees.team = 1;
            ctx.fog_set_sight(eyes, sees);
            const auto enemy = ctx.world().spawn(ponko::transform_at({14, 4}));
            ctx.fog_hide(enemy, 2);
            CHECK(ctx.hidden_in_fog(enemy) && !ctx.hidden_in_fog(eyes));
            ctx.fog_remember(enemy, 2, 1.5f);
            ctx.fog_reveal(3, {2, 2}, 1);
            CHECK(ctx.fog_at(3, {2, 2}).explored && !ctx.fog_at(3, {2, 2}).visible);
            ctx.fog_show({1, 3});
        });
    CHECK(tick == 4);
}

// Mud is dear, a cat never goes there, a ladder is climbed and a door waits for the game.
static void navigation_links() {
    constexpr std::uint8_t mud = 1;
    ponko::entity cat = 0, climber = 0, door = 0;
    int climbing = 0, waiting = 0;
    ponko::game("nav links", 1, 1)
        .fixed_hz(60)
        .sim_system([&](ponko::ctx& ctx) {
            CHECK(std::fabs(ctx.world().get<ponko::transform3d>(cat).position.x) > 1.4f
                  || std::fabs(ctx.world().get<ponko::transform3d>(cat).position.z) > 6);
            const auto on = ctx.nav_crossing_of(climber);
            CHECK(on.has_value() == (ctx.nav_state(climber)->status == PONKO_NAV_AGENT_CROSSING));
            if (!on) return;
            if (on->kind == PONKO_NAV_LINK_LADDER) ++climbing;
            if (on->kind == PONKO_NAV_LINK_DOOR && ++waiting == 30) {
                CHECK(on->link == door && on->progress == 0);
                ctx.finish_nav_crossing(climber);
            }
        })
        .run_headless(1200, [&](ponko::ctx& ctx) {
            const auto slab = [](ponko::vec3 at, ponko::vec3 size) {
                auto t = ponko::transform3d_at(at);
                t.scale = size;
                return t;
            };
            ponko::nav_sources sources;
            const auto cube = ponko::mesh_data::cube(1);
            sources.add_mesh(cube, slab({0, -0.5f, 0}, {24, 1, 20}));
            sources.add_mesh(cube, slab({16, 1, 0}, {8, 4, 20}));   // 3 m up, right behind it
            sources.add_mesh(cube, slab({26, 1, 0}, {8, 4, 20}));   // over a gap of 2 m
            sources.add_zone({0, 0, 0}, {4, 2, 14}, mud);
            throws([&] { sources.add_zone({0, 0, 0}, {0, 2, 14}, mud); });
            throws([&] { sources.set_area(15); });
            ctx.bake_navmesh(sources);
            const auto length = [&] {
                float sum = 0;
                const auto path = ctx.navmesh_find_path({-7, 0, 0}, {7, 0, 0});
                for (std::size_t i = 1; i < path.size(); ++i)
                    sum += std::hypot(path[i].x - path[i - 1].x, path[i].z - path[i - 1].z);
                return sum;
            };
            CHECK(length() < 14.5f);
            ctx.navmesh_set_area_cost(mud, 8);
            CHECK(length() > 18);
            ctx.navmesh_set_area_cost(mud, 1);
            throws([&] { ctx.navmesh_set_area_cost(mud, 0); });
            cat = ctx.world().spawn(ponko::transform3d_at({-7, 0, 0}));
            ctx.set_nav_agent(cat);
            ctx.set_nav_rules(cat, ponko::nav_rules().never(mud).without_links());
            ctx.set_nav_destination(cat, ponko::vec3{7, 0, 0});
            ctx.set_nav_link(ctx.world().spawn(), ponko::make_nav_link(PONKO_NAV_LINK_LADDER, {12, 0, 0}, {12, 3, 0}));
            door = ctx.world().spawn();
            ctx.set_nav_link(door, ponko::make_nav_link(PONKO_NAV_LINK_DOOR, {20, 3, 0}, {22, 3, 0}));
            auto bad = ponko::make_nav_link(PONKO_NAV_LINK_JUMP, {0, 0, 0}, {1, 0, 0});
            bad.kind = 99;
            throws([&] { ctx.set_nav_link(door, bad); });
            climber = ctx.world().spawn(ponko::transform3d_at({8, 0, 4}));
            ctx.set_nav_agent(climber);
            ctx.set_nav_destination(climber, ponko::vec3{26, 3, 0});
        });
    CHECK(climbing > 60 && waiting >= 30);
}

static void navigation_carving() {
    ponko::entity box = 0;
    int tick = 0;
    bool cut = false, restored = false;
    ponko::game("carve", 1, 1)
        .add_builtin(ponko::phase::after_physics, ponko::systems::step_navmesh3d)
        .sim_system([&](ponko::ctx& ctx) {
            ++tick;
            auto state = ctx.navmesh_update_carving(1);
            CHECK(state.first <= 1);
            if (tick == 20) {
                CHECK(!state.second);
                auto path = ctx.navmesh_find_path({-7, 0, 0}, {7, 0, 0});
                CHECK(path.size() >= 3);
                CHECK(!ctx.navmesh_sample_position({0, 0, 0}, 0.2f));
                cut = true;
                ctx.remove_nav(box);
            }
            if (tick == 40) {
                CHECK(!state.second);
                auto path = ctx.navmesh_find_path({-7, 0, 0}, {7, 0, 0});
                CHECK(path.size() == 2);
                restored = true;
            }
        }).run_headless(45, [&](ponko::ctx& ctx) {
            ponko::nav_sources sources;
            sources.add_mesh(ponko::mesh_data::plane(20), ponko::transform3d_at({0, 0, 0}));
            auto settings = ponko::nav_bake_defaults();
            settings.carving = true;
            ctx.bake_navmesh(sources, settings);
            box = ctx.world().spawn();
            ctx.set_nav_carve_obstacle(box, {0, 1, 0}, {1, 2, 4});
        });
    CHECK(cut && restored);
}

// A baked navmesh saved and loaded: the same answers, carving included, and a stale file told by its hash.
static void navigation_save_load() {
    ponko::game("save", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        ponko::nav_sources sources;
        sources.add_mesh(ponko::mesh_data::plane(20), ponko::transform3d_at({0, 0, 0}));
        sources.add_mesh(ponko::mesh_data::cube(4), ponko::transform3d_at({0, 2, 0}));
        auto settings = ponko::nav_bake_defaults();
        settings.carving = true;
        ctx.bake_navmesh(sources, settings);
        const auto baked = ctx.navmesh_find_path({-7, 0, 0}, {7, 0, 0});
        CHECK(baked.size() >= 3);
        const auto bytes = ctx.navmesh_to_bytes();
        CHECK(ctx.navmesh_inputs_hash() == sources.hash_inputs(settings));

        // Over another navmesh: the file's own comes back.
        ponko::nav_sources other;
        other.add_mesh(ponko::mesh_data::plane(40), ponko::transform3d_at({0, 0, 0}));
        ctx.bake_navmesh(other);
        CHECK(ctx.navmesh_find_path({-7, 0, 0}, {7, 0, 0}).size() == 2);
        ctx.load_navmesh(bytes);
        const auto loaded = ctx.navmesh_find_path({-7, 0, 0}, {7, 0, 0});
        CHECK(loaded.size() == baked.size());
        for (std::size_t i = 0; i < loaded.size(); ++i) {
            CHECK(loaded[i].x == baked[i].x && loaded[i].y == baked[i].y && loaded[i].z == baked[i].z);
        }
        CHECK(ctx.navmesh_inputs_hash() == sources.hash_inputs(settings));
        CHECK(ctx.navmesh_inputs_hash() != other.hash_inputs(settings));

        // It still carves: a box on the line closes it.
        ctx.set_nav_carve_obstacle(ctx.world().spawn(), {0, 1, 6}, {2, 2, 2});

        // A house is built, and only the tiles around it are baked.
        ponko::nav_sources built;
        built.add_mesh(ponko::mesh_data::plane(20), ponko::transform3d_at({0, 0, 0}));
        built.add_mesh(ponko::mesh_data::cube(3), ponko::transform3d_at({4, 0, 4}));   // too low to stand in
        CHECK(ctx.navmesh_sample_position({4, 0, 4}, 0.3f));
        CHECK(ctx.navmesh_rebake(built, {4, 0, 4}, {3, 3, 3}) <= 9);
        CHECK(!ctx.navmesh_sample_position({4, 0, 4}, 0.3f));
        throws([&] { ctx.navmesh_rebake(built, {4, NAN, 4}, {3, 3, 3}); });
        ctx.load_navmesh(bytes);
        // A damaged file throws, and the navmesh stays.
        auto damaged = bytes;
        damaged[damaged.size() / 2] ^= 1;
        bool refused = false;
        try { ctx.load_navmesh(damaged); } catch (const ponko::error&) { refused = true; }
        CHECK(refused);
        CHECK(ctx.navmesh_find_path({-7, 0, 0}, {7, 0, 0}).size() == baked.size());
        bool missing = false;
        try { ctx.load_navmesh("missing.nav"); } catch (const ponko::error&) { missing = true; }
        CHECK(missing);
    });
}

// A 20 m floor with a wall across the middle, open at one end: the agent walks around.
static void navigation() {
    ponko::entity walker = 0;
    std::size_t corners = 0;
    auto w = ponko::game("nav", 1, 1).run_headless(600, [&](ponko::ctx& ctx) {
        ponko::nav_sources sources;
        sources.add_mesh(ponko::mesh_data::plane(20), ponko::transform3d_at({0, 0, 0}));
        auto wall = ponko::mesh_data::cube(1);
        auto t = ponko::transform3d_at({0, 1, -2});
        t.scale = {1, 2, 16}; // x = -0.5..0.5, z = -10..6: open beyond z = 6
        sources.add_mesh(wall, t);
        ctx.bake_navmesh(sources);
        auto snapped = ctx.navmesh_sample_position({-5, 3, 0}, 5);
        CHECK(snapped && std::fabs(snapped->y) < 0.3f);
        auto path = ctx.navmesh_find_path({-5, 0, 0}, {5, 0, 0});
        auto status = ctx.navmesh_update_carving(0);
        CHECK(status.first == 0 && !status.second);
        ctx.set_nav_carve_obstacle(ctx.world().spawn(), {8, 1, 8}, {1, 2, 1});
        corners = path.size();
        CHECK(path.size() >= 3); // around the wall's end
        walker = ctx.world().spawn(ponko::transform3d_at({-5, 0, 0}));
        ctx.set_nav_agent(walker, 4);
        ctx.set_nav_avoidance(walker);
        throws([&] { ctx.set_nav_avoidance(walker, true, -1); });
        throws([&] { ctx.set_nav_avoidance(walker, true, 2, 0); });
        throws([&] { ctx.set_nav_avoidance(ctx.world().spawn()); });
        ctx.set_nav_destination(walker, ponko::vec3{5, 0, 0});
        throws([&] { ctx.set_nav_agent(walker, -1); });
        ponko::nav_sources empty;
        throws([&] { ctx.bake_navmesh(empty); });
    });
    auto end = w.get<ponko::transform3d>(walker).position;
    CHECK(corners >= 3);
    CHECK(std::fabs(end.x - 5) < 0.3f && std::fabs(end.z) < 0.3f);
}

static void particles3d() {
    ponko::game("particles", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto e = ctx.world().spawn(ponko::transform3d_at({0, 1, 0}));
        auto fire = ponko::particle_settings()
                        .rate(40)
                        .cone(0.3f)
                        .lifetime(0.5f, 1)
                        .size_over_life({{0, 1}, {1, 0}})
                        .color_over_life({{0, {1, 0.6f, 0.1f, 1}}, {1, {1, 0, 0, 0}}})
                        .blend(ponko::particle_blend::additive)
                        .max_particles(256);
        ctx.set_particle_emitter3d(e, fire);
        ctx.particle_burst(e, 20);
        // Particles simulate in the visual frame phase, which headless runs skip.
        CHECK(ctx.particle_live_count(e) == 0);
        throws([&] { ctx.set_particle_emitter3d(e, ponko::particle_settings().lifetime(0, 1)); });
        throws([&] { ctx.set_particle_emitter3d(e, ponko::particle_settings().lifetime(2, 1)); });
        throws([&] { ctx.set_particle_emitter3d(e, ponko::particle_settings().max_particles(0)); });
        // Directions and turbulence, then changes to the live emitter.
        auto dust = ponko::particle_settings()
                        .box({8, 2, 8})
                        .direction(ponko::particle_direction::random)
                        .turbulence(0.3f, 0.5f, {0.2f, 0, 0});
        ctx.set_particle_emitter3d(e, dust);
        ctx.set_particle_emitter3d(e, ponko::particle_settings().direction_along({0, -1, 0}).turbulence(0));
        ctx.set_particle_emitter3d(e, ponko::particle_settings().direction(ponko::particle_direction::outward));
        throws([&] { ctx.set_particle_emitter3d(e, ponko::particle_settings().direction_along({0, 0, 0})); });
        throws([&] { ctx.set_particle_emitter3d(e, ponko::particle_settings().turbulence(-1)); });
        ctx.particle_set_rate(e, 120);
        ctx.particle_set_gravity(e, {0, -0.4f, 0});
        ctx.particle_set_color_over_life(e, {{0, {1, 1, 1, 1}}, {1, {1, 1, 1, 0}}});
        ctx.particle_set_turbulence(e, 0.8f, 0.4f, {1, 0, 0});
        throws([&] { ctx.particle_set_rate(e, -1); });
        throws([&] { ctx.particle_set_turbulence(e, 1, -1); });
        ctx.remove_particle_emitter3d(e);
        throws([&] { ctx.particle_burst(e, 1); });
    });
}

static void particles2d() {
    ponko::game("particles 2d", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto e = ctx.world().spawn(ponko::transform_at({100, 100}));
        auto sparks = ponko::particle_settings2d()
                          .rate(0)
                          .burst(12)
                          .circle(4)
                          .lifetime(1, 2)
                          .size_over_life({{0, 1}, {1, 0}})
                          .color_over_life({{0, {1, 0.6f, 0.1f, 1}}, {1, {1, 0, 0, 0}}})
                          .blend(ponko::sprite_blend::additive)
                          .z(3)
                          .max_particles(64);
        ctx.set_particle_emitter2d(e, sparks);
        // Headless runs skip the frame phase; step the emitter by hand.
        CHECK(ctx.particle_live_count2d(e) == 0);
        ctx.particle_update2d(e, 0);
        CHECK(ctx.particle_live_count2d(e) == 12);
        ctx.particle_burst2d(e, 100);
        ctx.particle_update2d(e, 0.1f);
        CHECK(ctx.particle_live_count2d(e) == 64);
        throws([&] { ctx.set_particle_emitter2d(e, ponko::particle_settings2d().lifetime(0, 1)); });
        throws([&] { ctx.set_particle_emitter2d(e, ponko::particle_settings2d().size(2, 1)); });
        throws([&] { ctx.set_particle_emitter2d(e, ponko::particle_settings2d().max_particles(0)); });
        ctx.remove_particle_emitter2d(e);
        throws([&] { ctx.particle_burst2d(e, 1); });
    });
}

// An effect plays once and its entity goes by itself; a stopped emitter goes when it is over.
static void effects() {
    ponko::entity on_torch = 0, looping = 0;
    int alive_early = 0;
    auto world = ponko::game("effects", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 5) {
                alive_early = ctx.world().alive(on_torch) + ctx.world().alive(looping);
                ctx.particle_stop(looping);
            }
        }, "look")
        .run_headless(120, [&](ponko::ctx& ctx) {
            const auto sparks = ponko::particle_settings().rate(0).burst(8).lifetime(0.2f, 0.4f);
            const auto puff = ponko::particle_settings2d().rate(0).burst(8).lifetime(0.2f, 0.4f);
            ctx.play_effect(puff, {10, 20});
            ctx.play_effect(puff, {10, 20}, ponko::vec2{0, -1});
            ctx.play_effect(sparks, {0, 1, 0}, ponko::vec3{1, 0, 0});
            auto torch = ctx.world().spawn(ponko::transform3d_at({3, 0, 0}));
            on_torch = ctx.play_effect_on(torch, sparks, {0, 1, 0});
            CHECK(ctx.world().get<ponko::transform3d>(on_torch).position.y == 1);
            looping = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
            ctx.set_particle_emitter3d(looping, ponko::particle_settings().rate(20).lifetime(0.2f, 0.4f));
            ctx.particle_then_despawn(looping);
            throws([&] { ctx.play_effect(ponko::particle_settings().lifetime(0, 1), {0, 0, 0}); });
            throws([&] { ctx.particle_stop(torch); });
            // From files; one that isn't there throws when it is loaded and plays nothing.
            throws([&] { ctx.load_effect_file("effects/missing.json"); });
            CHECK(!ctx.world().alive(ctx.play_effect("effects/missing.json", ponko::vec2{1, 2})));
            CHECK(!ctx.world().alive(ctx.play_effect("effects/missing.json", ponko::vec3{1, 2, 3})));
            CHECK(!ctx.world().alive(ctx.play_effect_on(torch, "effects/missing.json", ponko::vec3{1, 2, 3})));
        });
    CHECK(alive_early == 2);
    CHECK(!world.alive(on_torch) && !world.alive(looping));
}

// A 4 x 4 m floor facing up, as a glTF file.
static void ribbons_and_decals() {
    const auto file = std::filesystem::temp_directory_path() / "ponko-cpp-floor.gltf";
    std::ofstream(file) << R"({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": 60, "uri": "data:application/octet-stream;base64,AAAAwAAAAAAAAABAAAAAQAAAAAAAAABAAAAAQAAAAAAAAADAAAAAwAAAAAAAAADAAAABAAIAAAACAAMA"}],
        "bufferViews": [{"buffer": 0, "byteLength": 48}, {"buffer": 0, "byteOffset": 48, "byteLength": 12}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-2, 0, -2], "max": [2, 0, 2]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"}]})";
    const std::string path = file.string();
    // The box's +Z turned up, 0.5 m wide and 0.2 m deep, at (1, 0, 0).
    const std::array<float, 16> down = {0.5f, 0, 0, 0,   0, 0, -0.2f, 0,   0, 0.5f, 0, 0,   1, 0, 0, 1};
    ponko::game("ribbons", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto e = ctx.world().spawn(ponko::transform3d_at({0, 1, 0}));
        auto tracer = ponko::trail3d(0.25f, 0.05f)
                          .width_over_age({{0, 0.1f}, {1, 0}})
                          .color_over_age({{0, {1, 0.8f, 0.3f, 1}}, {1, {1, 0.3f, 0, 0}}})
                          .blend(ponko::particle_blend::additive)
                          .min_distance(0.1f)
                          .max_points(32);
        ctx.set_trail3d(e, tracer);
        // Trails record in the visual frame phase, which headless runs skip.
        CHECK(ctx.trail3d_point_count(e) == 0);
        ctx.set_trail3d_emitting(e, false);
        ctx.clear_trail3d(e);
        throws([&] { ctx.set_trail3d(e, ponko::trail3d(0, 0.1f)); });
        throws([&] { ctx.set_trail3d(e, ponko::trail3d(1, -0.1f)); });
        throws([&] { ctx.set_trail3d(e, ponko::trail3d(1, 0.1f).max_points(1)); });
        throws([&] { ctx.set_trail3d(e, ponko::trail3d(1, 0.1f).width_over_age({{0, -1}})); });
        ctx.remove_trail3d(e);
        throws([&] { ctx.trail3d_point_count(e); });
        throws([&] { ctx.clear_trail3d(e); });

        auto beam = ponko::line3d({{0, 0, 0}, {0, 0, -20}}, 0.02f, ponko::colors::red)
                        .blend(ponko::particle_blend::additive)
                        .texture_length(2);
        ctx.set_line3d(e, beam);
        ctx.set_line3d(e, ponko::line3d({{0, 0, 0}, {1, 0, 0}, {1, 1, 0}}, 0.1f, ponko::colors::white)); // replaces it
        throws([&] { ctx.set_line3d(e, ponko::line3d({{0, 0, 0}, {1, 0, 0}}, -1, ponko::colors::white)); });
        throws([&] { ctx.set_line3d(e, ponko::line3d({{0, 0, 0}, {1, NAN, 0}}, 0.1f, ponko::colors::white)); });
        ctx.remove_line3d(e);

        auto floor = ctx.load_mesh_data(path.c_str());
        CHECK(floor.view().vertex_count == 4 && floor.view().index_count == 6);
        auto mark = floor.decal(down, 0.002f);
        auto view = mark.view();
        CHECK(view.index_count >= 3 && view.index_count % 3 == 0);
        for (std::size_t i = 0; i < view.vertex_count; i++) {
            CHECK(std::fabs(view.positions[i].x - 1) <= 0.26f && std::fabs(view.positions[i].z) <= 0.26f);
            CHECK(std::fabs(view.positions[i].y - 0.002f) < 1e-4f);
        }
        // A box that misses gives an empty decal; a broken projector throws.
        auto away = down;
        away[12] = 50;
        CHECK(floor.decal(away, 0.002f).view().index_count == 0);
        auto broken = down;
        broken[0] = NAN;
        throws([&] { floor.decal(broken, 0.002f); });
        throws([&] { ctx.load_mesh_data("no/such.glb"); });
    });
    std::filesystem::remove(file);
}

static void ui_panels() {
    ponko::game("ui panels", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        auto e = ctx.world().spawn(ponko::transform3d_at({0, 1.5f, -2}));
        auto texture = ctx.create_ui_panel(e, 600, 400, {1.2f, 0.8f});
        CHECK(texture.width == 600 && texture.height == 400);
        CHECK(ctx.world().has<ponko::model>(e));

        // The panel's UI takes the same calls as the screen's, in the panel's pixels.
        auto panel = ctx.panel_ui(e);
        auto root = panel.add_panel(u::none, u::layout().column().size(u::percent(1), u::percent(1)).padding(20));
        auto buy = panel.add_button(root, "Buy", u::layout().size(200, 60).shrink(0));
        panel.push_screen(root);
        panel.layout_for({600, 400});
        CHECK(panel.top_screen() == root && panel.rect(buy).max.x == 220 && panel.rect(root).max.y == 400);
        CHECK(!ctx.ui_retained().top_screen());  // the screen's own UI is a different tree

        auto input = u::default_input();
        input.pointer = {50, 50};
        input.pressed = input.held = true;
        panel.frame({600, 400}, input);
        input.pressed = input.held = false;
        input.released = true;
        panel.frame({600, 400}, input);
        auto events = panel.events();
        CHECK(events.size() == 1 && events[0].kind == u::event_kind::clicked && events[0].node == buy);
        CHECK(ctx.ui_retained().events().empty());

        // Headless runs don't give panels the mouse; the calls still work.
        ctx.set_ui_pointer_ray({0, 1.5f, 0}, {0, 0, -1});
        CHECK(!ctx.ui_panel_pointer(e));
        ctx.set_ui_panel_interactive(e, false);
        ctx.clear_ui_pointer_ray();
        throws([&] { ctx.set_ui_pointer_ray({0, 0, 0}, {0, 0, 0}); });
        throws([&] { ctx.create_ui_panel(e, 0, 10, {1, 1}); });
        throws([&] { ctx.create_ui_panel(e, 10, 10, {-1, 1}); });
        ctx.remove_ui_panel(e);
        throws([&] { panel.add_panel(u::none); });  // no panel on it now
        throws([&] { ctx.ui_panel_pointer(e); });
    });
}

// Layout presets, the theme, titles, names and take_click.
static void retained_ui_presets() {
    ponko::game("retained ui presets", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        auto ui = ctx.ui_retained();
        const ponko::vec2 window{800, 600};
        auto root = ui.add_panel(u::none, u::fill().padding(10).gap(5));
        auto title = ui.add_title(root, "Shop", u::row(40));
        auto bar = ui.add_panel(root, u::row(50).gap(10));
        auto side = ui.add_panel(bar, u::column(120));
        auto buy = ui.add_button(bar, "Buy", u::fixed(100, 30));
        auto map = ui.add_panel(root, u::anchored(0.75f, 0, 0.25f, 0.25f));
        // Fading as one image: off by default, on once set.
        CHECK(!ui.fades_as_group(root));
        ui.set_fade_as_group(root);
        CHECK(ui.fades_as_group(root) && !ui.fades_as_group(bar));
        throws([&] { ui.set_fade_as_group(9999); });
        ui.push_screen(root);
        auto dialog = ui.add_panel(u::none, u::centered(200, 100).top(40));
        ui.push_modal(dialog);
        ui.layout_for(window);
        CHECK(ui.rect(title).min.y == 10 && ui.rect(title).max.x == 790);
        CHECK(ui.rect(bar).min.y == 55 && ui.rect(side).max.x == 130 && ui.rect(side).max.y == 105);
        CHECK(ui.rect(buy).min.x == 140 && ui.rect(buy).max.x == 240);
        CHECK(ui.rect(map).min.x == 600 && ui.rect(map).max.y == 150);
        CHECK(ui.rect(dialog).min.x == 300 && ui.rect(dialog).min.y == 40);
        CHECK(ui.pop_screen() == dialog);

        // One theme for the tree and the immediate widgets.
        auto theme = ui.theme();
        CHECK(theme.title_size > theme.text_size && ui.resolved_paint(title).font_size == theme.title_size);
        theme.accent = theme.border = {0, 1, 0, 1};
        theme.title = {1, 1, 0, 1};
        theme.title_size = 30;
        ui.set_theme(theme);
        CHECK(ui.theme().title_size == 30 && ui.resolved_paint(title).font_size == 30);
        CHECK(ui.resolved_paint(buy).border.g == 1 && ctx.ui_style().accent.g == 1);
        // A paint started from the node's own, one field changed.
        PonkoUiPaint bigger = ui.resolved_paint(buy);
        bigger.font_size = 40;
        ui.set_paint(buy, ponko::ui::paint(bigger));
        CHECK(ui.resolved_paint(buy).font_size == 40 && ui.resolved_paint(buy).border.g == 1);
        theme.border_width = -1;
        throws([&] { ui.set_theme(theme); });

        // Names instead of a list of ids.
        ui.set_name(buy, "shop.buy");
        CHECK(ui.find("shop.buy") == buy && ui.name(buy) == "shop.buy" && !ui.find("shop.sell"));
        ui.set_name(side, "shop.buy");  // moves the name
        CHECK(ui.find("shop.buy") == side && ui.name(buy).empty());

        // take_click: the last click's node, once.
        auto input = u::default_input();
        input.pointer = {190, 70};
        input.pressed = input.held = true;
        ui.frame(window, input);
        input.pressed = input.held = false;
        input.released = true;
        ui.frame(window, input);
        CHECK(ui.take_click() == buy && !ui.take_click());
        ui.remove(root);
        CHECK(!ui.find("shop.buy"));
    });
}

// A still screen costs no layout: the count of layouts stays the same.
static void retained_ui_still_screen_costs_no_layout() {
    ponko::game("retained ui layout passes", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        auto ui = ctx.ui_retained();
        const ponko::vec2 window{800, 600};
        auto hud = ui.add_panel(u::none, u::fill().padding(10));
        auto score = ui.add_label(hud, "Score: 0", u::row(30));
        ui.show_hud(hud);
        ui.frame(window);
        const auto laid_out = ui.layout_passes();
        CHECK(laid_out >= 1);
        for (int i = 0; i < 10; ++i) {
            ui.set_text(score, "Score: 0");  // what the label already shows
            ui.frame(window);
        }
        CHECK(ui.layout_passes() == laid_out);
        ui.set_text(score, "Score: 10");
        ui.frame(window);
        CHECK(ui.layout_passes() == laid_out + 1);
    });
}

// What a screen reader reads of a UI, what changed, and what it can ask.
static void retained_ui_access() {
    ponko::game("retained ui access", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        auto ui = ctx.ui_retained();
        const ponko::vec2 window{800, 600};
        auto root = ui.add_panel(u::none, u::fill());
        auto play = ui.add_button(root, "Play", u::row(30));
        auto volume = ui.add_slider(root, 0.5f, u::row(30));
        auto name = ui.add_text_input(root, "Ann", u::row(30));
        auto music = ui.add_toggle(root, "Music", true, u::row(30));
        ui.push_screen(root);

        // Names, descriptions and live regions.
        CHECK(ui.accessible_name(play) == "Play" && ui.accessible_name(volume).empty());
        ui.set_accessible_name(volume, "Volume");
        ui.set_accessible_description(play, "Starts a run");
        ui.set_live_region(play, u::live::polite);
        CHECK(ui.accessible_name(volume) == "Volume" && ui.accessible_description(play) == "Starts a run");
        CHECK(ui.live_region(play) == u::live::polite && ui.live_region(volume) == u::live::off);
        ui.frame(window);
        CHECK(ui.access_text().rfind("group\n  button \"Play\" description=\"Starts a run\" live=polite focusable\n", 0) == 0);

        // The snapshot: everything at first, then nothing, then what changed.
        u::access access;
        auto first = access.update(ui);
        CHECK(first.any && first.screens_changed && first.changed == std::vector<u::id>({root, play, volume, name, music}));
        CHECK(access.size() == 5 && access.at(0).id == root && access.children(root).size() == 4);
        auto slider = access.find(volume);
        CHECK(slider && slider->role == PONKO_UI_ROLE_SLIDER && slider->value == 0.5f && slider->focusable);
        CHECK(access.name(volume) == "Volume" && access.description(play) == "Starts a run");
        CHECK(access.value_text(name) == "Ann" && access.find(name)->has_selection && !access.focus());
        CHECK(access.find(music)->value_kind == PONKO_UI_ACCESS_VALUE_CHECKED && access.find(music)->value == 1.0f);
        CHECK(!access.update(ui).any);

        // Requests do what keys do.
        ui.access_action(u::access_action_kind::activate, play);
        ui.access_action(u::access_action_kind::decrement, volume);
        ui.access_action(u::access_action_kind::set_value, music, 0.0f);
        ui.access_action(u::access_action_kind::set_text, name, 0.0f, "Bea");
        ui.frame(window);
        auto events = ui.events();
        CHECK(events.size() == 4 && events[0].kind == u::event_kind::clicked && events[0].node == play);
        CHECK(ui.focus() == play && ui.text(name) == "Bea" && ui.value(music) == 0.0f);
        auto after = access.update(ui);
        CHECK(after.any && after.focus_changed && after.changed.size() == 4 && after.removed.empty());
        CHECK(access.focus() == play && access.find(play)->focused && access.value_text(name) == "Bea");

        // A modal dialog covers the menu; a reset reports everything again.
        auto dialog = ui.add_panel(u::none, u::centered(200, 100));
        ui.push_modal(dialog);
        ui.frame(window);
        auto covered = access.update(ui);
        CHECK(covered.screens_changed && covered.removed.size() == 5 && covered.changed == std::vector<u::id>({dialog}));
        CHECK(!access.find(play) && access.find(dialog)->modal && access.find(dialog)->role == PONKO_UI_ROLE_DIALOG);
        throws([&] { access.name(play); });  // not exposed
        access.reset();
        CHECK(access.update(ui).changed.size() == 1);
        throws([&] { ui.set_accessible_name(999999, "x"); });
        u::access moved = std::move(access);
        CHECK(moved.size() == 1);
    });
}

static void retained_ui() {
    ponko::game("retained ui", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto ui = ctx.ui_retained();
        const ponko::vec2 window{800, 600};
        namespace u = ponko::ui;
        auto root = ui.add_panel(u::none, u::layout().column().size(400, 300).padding(10).gap(5));
        auto label = ui.add_label(root, "Title", u::layout().size(100, 20).shrink(0));
        auto go = ui.add_button(root, "Go", u::layout().size(200, 40).shrink(0));
        auto gift = ui.add_toggle(root, "Gift", false, u::layout().size(100, 20).shrink(0));
        auto volume = ui.add_slider(root, 0.25f, u::layout().size(200, 20).shrink(0));
        auto note = ui.add_text_input(root, "hi", u::layout().size(200, 30).shrink(0));
        auto widgets = ui.add_panel(u::none, u::layout());
        auto number = ui.add_number_field(widgets, 5.0, u::layout());
        ui.set_number_range(number, 0.0, 10.0, 2.0);
        auto limits = ui.number_range(number);
        CHECK(limits.min == 0.0 && limits.max == 10.0 && limits.step == 2.0);
        auto list = ui.add_list(widgets, 20.0f, 4, u::layout());
        ui.set_list_len(list, 100);
        CHECK(ui.list_len(list) == 100);
        CHECK(!ui.tooltip(number));
        ui.set_tooltip(number, "Continue");
        CHECK(ui.tooltip(number) == "Continue");
        CHECK(!ui.top_screen() && !ui.wants_keyboard());
        ui.push_screen(root);
        CHECK(ui.top_screen() == root && ui.wants_keyboard());
        ui.layout_for(window);
        CHECK(ui.rect(go).min.y == 35 && ui.rect(go).max.x == 210);
        CHECK(ui.text(label) == "Title" && ui.value(volume) == 0.25f);
        CHECK(ui.hit_test({50, 50}) == go && !ui.hit_test({700, 500}));

        // The list's first rows are news of their own.
        auto input = u::default_input();
        ui.frame(window, input);
        auto first = ui.events();
        CHECK(first.size() == 1 && first[0].kind == u::event_kind::rows_shown && first[0].node == list);

        // A click is a press, then a release over the same button.
        input.pointer = {50, 50};
        input.pressed = input.held = true;
        ui.frame(window, input);
        input.pressed = input.held = false;
        input.released = true;
        ui.frame(window, input);
        auto events = ui.events();
        CHECK(events.size() == 1 && events[0].kind == u::event_kind::clicked && events[0].node == go);
        CHECK(!ui.next_event() && ui.focus() == go);

        // Text, values and enabled state.
        ui.set_text(go, "Buy");
        CHECK(ui.text(go) == "Buy");
        ui.set_value(gift, 1);
        ui.set_value(volume, 9);
        CHECK(ui.value(gift) == 1 && ui.value(volume) == 1);
        ui.set_enabled(go, false);
        input.pointer = {50, 50};
        input.pressed = input.held = true; input.released = false;
        ui.frame(window, input);
        input.pressed = input.held = false; input.released = true;
        ui.frame(window, input);
        CHECK(ui.events().empty());

        // Typing into the input after focusing it.
        input = u::default_input();
        input.pointer = {205, 145};
        input.pressed = input.held = true;
        ui.frame(window, input);
        input = u::default_input();
        input.pointer = {205, 145};
        input.released = true;
        ui.frame(window, input);
        input = u::default_input();
        input.text = "!?";
        ui.frame(window, input);
        CHECK(ui.text(note) == "hi!?");
        events = ui.events();
        CHECK(events.size() == 1 && events[0].kind == u::event_kind::changed && events[0].node == note);

        // Modal screens stack, and Cancel pops the top one.
        auto dialog = ui.add_panel(u::none, u::layout().size(100, 100));
        CHECK(!ui.mode_of_screen(dialog));
        ui.push_modal(dialog);
        CHECK(ui.top_screen() == dialog && ui.wants_pointer());
        CHECK(ui.mode_of_screen(dialog) == u::screen_mode::modal);
        input = u::default_input();
        input.cancel = true;
        ui.frame(window, input);
        events = ui.events();
        CHECK(events.size() == 1 && events[0].kind == u::event_kind::screen_popped && events[0].node == dialog);
        CHECK(ui.top_screen() == root);
        ui.push_screen(dialog);
        CHECK(ui.mode_of_screen(dialog) == u::screen_mode::modeless);
        CHECK(ui.pop_screen() == dialog);
        CHECK(!ui.mode_of_screen(dialog));
        ui.push_screen(dialog, u::screen_mode::modal);  // the mode as a value
        CHECK(ui.top_screen() == dialog && ui.wants_pointer());
        CHECK(ui.pop_screen() == dialog);
        throws([&] { ui.push_screen(go); });    // it has a parent
        throws([&] { ui.push_screen(root); });  // already a screen

        // Grid tracks, spans and absolute positions.
        auto grid = ui.add_panel(u::none, u::layout().grid({u::fr(1), u::fr(1), u::fr(1)}).auto_rows({u::track_points(40)}).size(300, 200));
        auto cell = ui.add_panel(grid);
        auto wide = ui.add_panel(grid, u::layout().grid_column(u::grid_auto(), u::span(2)));
        auto corner = ui.add_panel(u::none, u::layout().position(u::position::relative).size(200, 100));
        auto pinned = ui.add_panel(corner, u::layout().absolute().size(u::percent(0.5f), u::points(30))
                                               .inset(u::points(20), u::automatic(), u::automatic(), u::points(10)));
        for (auto screen : {grid, corner}) ui.push_screen(screen);
        ui.layout_for(window);
        CHECK(ui.rect(cell).max.x == 100);
        CHECK(ui.rect(wide).min.x == 100 && ui.rect(wide).max.x == 300);  // the next two columns
        CHECK(ui.rect(pinned).min.x == 10 && ui.rect(pinned).min.y == 20 && ui.rect(pinned).max.x == 110);

        // Named areas, owned builders, repeats and named line setters.
        auto named_layout = u::layout().grid({u::repeat(2, u::fr(1))})
            .grid_rows({u::track_points(40), u::track_points(160)})
            .areas({"header header", "side main"}).size(300, 200);
        auto copied = named_layout;
        auto named = ui.add_panel(u::none, copied);
        auto main = ui.add_panel(named, u::layout().area(std::string("main")));
        ui.push_screen(named);
        ui.layout_for(window);
        CHECK(ui.rect(main).min.x == 150 && ui.rect(main).min.y == 40);
        CHECK(ui.rect(main).max.x == 300 && ui.rect(main).max.y == 200);
        throws([&] { ui.set_grid_template_areas(named, {"x x", "x y"}); });
        ui.set_grid_line_names(named, 0, {"left", "right"});
        ui.set_grid_named_line(main, 0, false, "left", 1);
        ui.set_grid_named_line(main, 0, true, "right", 1);
        ui.layout_for(window);
        CHECK(ui.rect(main).min.x == 0 && ui.rect(main).max.x == 300);
        auto repeated_names = ui.add_panel(u::none, u::layout()
            .grid({u::repeat(2, u::fr(1)).names({"begin", "finish"})}).size(300, 100));
        auto repeated_item = ui.add_panel(repeated_names);
        ui.set_grid_named_line(repeated_item, 0, false, "begin", 2);
        ui.set_grid_named_line(repeated_item, 0, true, "finish", -1);
        ui.push_screen(repeated_names);
        ui.layout_for(window);
        CHECK(ui.rect(repeated_item).min.x == 150 && ui.rect(repeated_item).max.x == 300);
        throws([&] { ui.add_panel(u::none, u::layout().grid({u::repeat(2, u::fr(1)).names({"bad"})})); });
        // A named span: from line 1 to the second line called "edge".
        auto spans = ui.add_panel(u::none, u::layout().grid({u::track_points(100), u::track_points(100),
            u::track_points(100), u::track_points(100)}).size(400, 100));
        ui.set_grid_line_names(spans, 0, {"", "", "edge", "", "edge"});
        auto spanned = ui.add_panel(spans, u::layout().grid_column(u::line(1)));
        ui.set_grid_named_span(spanned, 0, true, "edge", 2);
        throws([&] { ui.set_grid_named_span(spanned, 0, true, "edge", 0); });
        ui.push_screen(spans);
        ui.layout_for(window);
        CHECK(ui.rect(spanned).min.x == 0 && ui.rect(spanned).max.x == 400);
        ui.set_grid_named_span(spanned, 0, true, "edge");
        ui.layout_for(window);
        CHECK(ui.rect(spanned).max.x == 200);
        ui.set_grid_area(main, "main");
        ui.layout_for(window);
        CHECK(ui.rect(main).min.x == 150);
        for (auto component : {u::auto_fill(u::track_points(100)), u::auto_fit({u::track_points(100)})}) {
            auto repeated = ui.add_panel(u::none, u::layout().grid({component}).size(300, 100));
            auto item = ui.add_panel(repeated);
            ui.push_screen(repeated);
            ui.layout_for(window);
            CHECK(ui.rect(item).max.x == 100);
        }
        throws([&] { ui.add_panel(u::none, u::layout().grid({u::repeat(0, u::fr(1))})); });
        throws([&] { ui.add_panel(u::none, u::layout().grid({u::auto_fill(u::fr(1))})); });

        // Paint, scrolling and scale.
        ui.set_paint(go, u::paint().background({1, 0, 0, 1}).border({1, 1, 1, 1}, 2).font_size(24).wrap().align(u::text_align::center));
        auto scroll = ui.add_scroll(u::none, u::layout().size(100, 100));
        ui.add_panel(scroll, u::layout().size(100, 400).shrink(0));
        ui.push_screen(scroll);
        ui.layout_for(window);
        ui.set_scroll(scroll, {0, 9999});
        ui.layout_for(window);
        CHECK(ui.scroll(scroll).y == 300);
        ui.set_scale(2);
        ui.layout_for(window);
        CHECK(ui.rect(scroll).max.x == 200);
        throws([&] { ui.set_paint(go, u::paint().font({99}, 16)); });

        // Removing a node takes its children, and its ids stay invalid.
        ui.remove(root);
        for (auto gone : {root, go, note}) {
            throws([&] { (void)ui.rect(gone); });
            throws([&] { ui.set_text(gone, "x"); });
        }
        throws([&] { ui.add_panel(root); });
        throws([&] { ui.add_panel(u::none, u::layout().display(static_cast<u::display>(99))); });
    });
}

// Text in the 2D world comes back as it was set, and goes away.
static void world_text2d() {
    ponko::game("c++ 2D world text", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        const ponko::entity e = ctx.world().spawn(ponko::transform_at({0, 0}));
        ponko::text2d sign("Shop");
        ctx.set_text2d(e, sign);
        const PonkoText2D standard = ponko_text2d_default();
        CHECK(standard.size == sign.size && standard.halo == sign.halo && standard.align == std::uint32_t(sign.align));
        const auto shown = ctx.text2d(e);
        CHECK(shown && shown->text == "Shop" && shown->size == sign.size && shown->halo);
        PonkoText2D look{};
        std::size_t length = 0;
        CHECK(ponko_ctx_text2d(ctx.raw(), e, &look) == PONKO_OK && look.size == sign.size);
        CHECK(ponko_ctx_text2d_text(ctx.raw(), e, nullptr, 0, &length) == PONKO_OK && length == 4);
        ctx.remove_text2d(e);
        CHECK(!ctx.text2d(e));
        CHECK(ponko_ctx_text2d_text(ctx.raw(), e, nullptr, 0, &length) == PONKO_NOT_FOUND);
        ctx.remove_audio_source2d(e); // nothing to take off
    });
}

static void world_text() {
    ponko::game("text", 1, 1).run_headless(0, [](ponko::ctx& c) {
        auto e = c.world().spawn();
        CHECK(!c.text3d(e));
        ponko::text3d t("Hello\nworld");
        t.size = .5f; t.align = ponko::text_align::start;
        t.billboard = true; t.outline_width = .06f;
        c.set_text3d(e, t);
        auto got = c.text3d(e);
        CHECK(got && got->text == t.text && got->size == .5f && got->billboard);
        CHECK(got->align == t.align && got->outline_width == .06f);
        t.text = "Changed"; c.set_text3d(e, t);
        CHECK(c.text3d(e)->text == "Changed");
        t.font.id = UINT32_MAX;
        throws([&] { c.set_text3d(e, t); });
        CHECK(c.text3d(e)->text == "Changed");
        t.font.id = 0; t.align = static_cast<ponko::text_align>(99);
        throws([&] { c.set_text3d(e, t); });
        c.remove_text3d(e); CHECK(!c.text3d(e));
        c.world().despawn(e);
        throws([&] { (void)c.text3d(e); });
    });
}
// Replication helpers: sequence numbers, authority, snapshots and interest.
static void replication() {
    CHECK(ponko::seq_newer(0, 65535) && !ponko::seq_newer(5, 5) && ponko::seq_diff(1, 65535) == 2);
    CHECK(ponko::stamp_newer({1, 0}, {0, 60000}) && !ponko::stamp_newer({0, 7}, {0, 7}));

    ponko::authority car(0);
    CHECK(car.check(0, 0) == ponko::authority_check::accept);
    CHECK(car.handoff(1) == 1 && car.owner() == 1 && car.epoch() == 1);
    CHECK(car.check(0, 0) == ponko::authority_check::stale);
    CHECK(car.check(0, 1) == ponko::authority_check::wrong_owner);
    CHECK(car.check(1, 2) == ponko::authority_check::ahead);
    CHECK(!car.adopt(2, 1) && car.owner() == 1); // simultaneous handoff: the lower id wins
    CHECK(car.adopt(2, 2) && car.owner() == 2);

    ponko::latest_wins filter;
    CHECK(filter.accept(5, std::uint16_t(3)) && !filter.accept(5, std::uint16_t(2)) && !filter.accept(5, std::uint16_t(3)));
    CHECK(filter.accept(5, ponko::update_stamp{1, 0})); // a new epoch beats any sequence number
    CHECK(filter.size() == 1);
    filter.forget(5);
    CHECK(filter.accept(5, std::uint16_t(1)) && filter.size() == 1);
    auto moved = std::move(filter);
    moved.clear();
    CHECK(moved.size() == 0);

    ponko::snapshot_stream stream;
    CHECK(!stream.sample(0) && !stream.clock_offset());
    for (int n = 0; n < 20; n++) {
        auto p = ponko::moving(ponko::pose_at({float(n), 0, 0}), {20, 0, 0});
        CHECK(stream.push(5000 + n * 0.05, n * 0.05 + 0.03, p) == ponko::snapshot_push::added);
    }
    CHECK(stream.push(5000, 1.0, ponko::pose_at({0, 0, 0})) == ponko::snapshot_push::duplicate);
    auto shown = stream.sample(1.0);
    CHECK(shown && shown->state == ponko::snapshot_state::interpolated && std::fabs(shown->value.position.x - 17.4f) < 0.05f);
    CHECK(stream.sample(1.2)->state == ponko::snapshot_state::extrapolated);
    CHECK(stream.sample(5.0)->state == ponko::snapshot_state::held);
    CHECK(stream.size() == 20 && stream.clock_offset() && std::fabs(*stream.clock_offset() + 4999.97) < 0.01);
    stream.set_delay(0);
    throws([&] { stream.set_delay(-1); });
    stream.clear();
    CHECK(stream.size() == 0 && !stream.sample(1.0));
    auto config = ponko::snapshot_defaults();
    config.capacity = 1;
    throws([&] { ponko::snapshot_stream bad(config); });

    ponko::interest interest;
    std::vector<ponko::interest_viewer> viewers{{1, {0, 0, 0}}};
    std::vector<ponko::interest_entity> world{{10, {10, 0, 0}}, {20, {100, 0, 0}}, {30, {900, 0, 0}}};
    interest.update(0, viewers, world);
    auto entries = interest.entries(1);
    CHECK(entries.size() == 2 && entries[0].entity == 10 && entries[0].tier == 0 && entries[1].tier == 1 && entries[1].send);
    CHECK(interest.changes().size() == 2 && interest.changes()[0].kind == PONKO_INTEREST_ENTERED);
    int near_sent = 0, mid_sent = 0;
    for (std::uint64_t tick = 1; tick <= 8; tick++) {
        interest.update(tick, viewers, world);
        CHECK(interest.changes().empty());
        for (auto& e : interest.entries(1)) (e.tier == 0 ? near_sent : mid_sent) += e.send;
    }
    CHECK(near_sent == 8 && mid_sent == 2); // every tick, and every 4th
    interest.update(9, {}, world); // nobody is looking any more
    CHECK(interest.entries(1).empty() && interest.changes().size() == 2);
    interest.remove_peer(1);
    auto bad = ponko::interest_defaults();
    bad.hysteresis = 99;
    throws([&] { ponko::interest invalid(bad); });
}

static void profiling() {
    auto work = [](ponko::ctx&) {
        PONKO_PROFILE_SCOPE("cpp_work");
        volatile float x = 0;
        for (int i = 0; i < 3000; ++i) x = x + std::sqrt(float(i));
    };
    auto leaky = [](ponko::ctx&) { int* p = new int[4]; *static_cast<volatile int*>(p) = 7; delete[] p; };
    auto run = ponko::game("p", 1, 1)
        .sim_system(work, "work")
        .sim_system(leaky, "leaky")
        .profile_headless(5, 40, [](ponko::ctx& ctx) { ctx.world().spawn(Pos{1, 2}); });
    CHECK(run.world.size() == 1);
    const std::string text = run.report.text();
    CHECK(text.find("40 frames") != std::string::npos && text.find("cpp_work") != std::string::npos);
    // C++ `new` is counted: the leaky system is named, the other isn't.
    CHECK(text.find("`leaky` allocates") != std::string::npos);
    CHECK(text.find("`work` allocates") == std::string::npos);
    CHECK(run.report.within(R"({"frame_p99_ms": 1000, "systems": {"work": 1000}})"));
    const std::string broken = run.report.check(R"({"allocs_per_frame": 0, "scopes": {"cpp_work": 0}})");
    CHECK(broken.find("allocations per frame") != std::string::npos && broken.find("cpp_work") != std::string::npos);
    CHECK(run.report.regressions(run.report).empty());
    // GPU memory: a headless run opens no GPU, so the report has none and a
    // memory budget breaks as "not measured", never as 0.
    CHECK(run.report.json().find("\"gpu_memory\": null") != std::string::npos);
    CHECK(run.report.check(R"({"gpu_memory_mb": 512})").find("GPU memory") != std::string::npos);
    throws([&] { (void)run.report.check("not json"); });
    const auto file = std::filesystem::temp_directory_path() / "ponko-cpp-report.json";
    run.report.save(file.string().c_str());
    CHECK(ponko::perf_report::load(file.string().c_str()).json() == run.report.json());
    std::filesystem::remove(file);
    // Scopes and profiling toggles work from a live ctx too.
    ponko::game("q", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ctx.set_profiling(true);
        CHECK(ctx.perf_report().json().size() > 2);
        ctx.set_profiling(false);
        // Headless: no renderer, so nothing uploaded to the GPU.
        const ponko::gpu_uploads uploads = ctx.gpu_uploads();
        CHECK(uploads.bytes == 0 && uploads.buffers_created == 0 && uploads.reallocations == 0);
    });
}

// Animator parameters a layer reads (bool, trigger, float), a 2D blend tree,
// and the C++ face of the 3D joint kinds, queries and clock.
static void animator_layers_and_blend_trees() {
    const auto file = write_rise_gltf("ponko-cpp-layers.gltf");
    const std::string path = file.string();
    ponko::game("layers", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        auto rise = ctx.load_clip(path.c_str(), "rise");
        auto e = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        ctx.load_skeleton(e, path.c_str());
        auto arm = *ctx.find_joint(e, "arm");

        // The base animation holds still; a layer rises when told to.
        ponko::animation_graph_builder base;
        base.add_state(ponko::motion::of(rise), 0);
        ctx.set_animator(e, base.build(0));
        ctx.animator_set_manual(e, true);

        ponko::animation_graph_builder lb;
        auto flag = lb.add_bool();
        auto fire = lb.add_trigger();
        auto amount = lb.add_float();
        auto idle = lb.add_state(ponko::motion::of(rise), 0);
        auto run = lb.add_state(ponko::motion::of(rise), 1, std::nullopt, false);
        auto by_flag = lb.add_transition(idle, run, 0);
        lb.add_condition(by_flag, PONKO_CONDITION_BOOL, flag, 1);
        auto by_trigger = lb.add_transition(idle, run, 0);
        lb.add_condition(by_trigger, PONKO_CONDITION_TRIGGER, fire);
        auto by_float = lb.add_transition(idle, run, 0);
        lb.add_condition(by_float, PONKO_CONDITION_GREATER, amount, 0.5f);
        auto overlay = lb.build(idle);
        auto layer = ctx.animator_add_layer(e, overlay, ponko::layer_blend::override_pose);

        auto arm_y = [&] { return ctx.joint_pose(e, arm).position.y; };
        auto back_to_idle = [&] {
            ctx.animator_layer_crossfade(e, layer, idle, 0);
            ctx.animator_update(e, 0);
            CHECK(std::fabs(arm_y()) < 1e-4f);
        };
        ctx.animator_update(e, 0.5f);
        CHECK(std::fabs(arm_y()) < 1e-4f); // nothing asked the layer to move

        ctx.animator_layer_set_bool(e, layer, flag, true);
        ctx.animator_update(e, 0);
        ctx.animator_update(e, 0.5f);
        CHECK(std::fabs(arm_y() - 1.0f) < 1e-4f); // by the bool
        ctx.animator_layer_set_bool(e, layer, flag, false);
        back_to_idle();

        ctx.animator_layer_set_trigger(e, layer, fire);
        ctx.animator_update(e, 0);
        ctx.animator_update(e, 0.5f);
        CHECK(std::fabs(arm_y() - 1.0f) < 1e-4f); // by the trigger
        back_to_idle();

        ctx.animator_layer_set_float(e, layer, amount, 1.0f);
        ctx.animator_update(e, 0);
        ctx.animator_update(e, 0.5f);
        CHECK(std::fabs(arm_y() - 1.0f) < 1e-4f); // by the float
        throws([&] { ctx.animator_layer_set_float(e, layer + 1, amount, 1.0f); }); // no such layer
        throws_invalid([&] { ctx.animator_layer_set_bool(e, layer, amount, true); }, "not a bool"); // amount is a float

        // A base graph with a trigger: it fires once and is used up.
        ponko::animation_graph_builder tb;
        auto go = tb.add_trigger();
        auto first = tb.add_state(ponko::motion::of(rise), 0);
        auto second = tb.add_state(ponko::motion::of(rise), 0);
        auto t = tb.add_transition(first, second, 0);
        tb.add_condition(t, PONKO_CONDITION_TRIGGER, go);
        auto second_entity = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        ctx.load_skeleton(second_entity, path.c_str());
        ctx.set_animator(second_entity, tb.build(first));
        ctx.animator_set_manual(second_entity, true);
        ctx.animator_update(second_entity, 0.1f);
        CHECK(ctx.animator_state(second_entity) == first);
        ctx.animator_set_trigger(second_entity, go);
        ctx.animator_update(second_entity, 0);
        CHECK(ctx.animator_state(second_entity) == second);

        // A 2D blend tree of the same clip at three points plays the clip
        // wherever the two parameters put the blend.
        ponko::animation_graph_builder bb;
        auto x = bb.add_float();
        auto y = bb.add_float();
        auto tree = ponko::motion::blend2d(x, y);
        tree.add(0, 0, ponko::motion::of(rise)).add(1, 0, ponko::motion::of(rise)).add(0, 1, ponko::motion::of(rise), 1);
        bb.add_state(std::move(tree), 1);
        auto third = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
        ctx.load_skeleton(third, path.c_str());
        ctx.set_animator(third, bb.build(0));
        ctx.animator_set_manual(third, true);
        ctx.animator_set_float(third, x, 0.3f);
        ctx.animator_set_float(third, y, 0.6f);
        ctx.animator_update(third, 0.5f);
        CHECK(std::fabs(ctx.joint_pose(third, arm).position.y - 1.0f) < 1e-4f);
    });
    std::filesystem::remove(file);
}

// Joint kinds, 3D queries, 3D body kinds, gravity, the clock, idle input and
// the headless camera helpers, through the C++ wrapper.
static void headless_wrapper_calls() {
    // Joints: which axes each kind leaves free.
    {
        auto count = [](const ponko::joint3d& j, PonkoJointMotionKind kind) {
            int n = 0;
            for (auto& axis : j.axes) n += axis.kind == kind;
            return n;
        };
        CHECK(count(ponko::fixed_joint3d(1, 2), PONKO_JOINT_LOCKED) == 6);
        CHECK(count(ponko::generic_joint3d(1, 2), PONKO_JOINT_FREE) == 6);
        auto slider = ponko::slider_joint3d(1, 2);
        CHECK(slider.axes[ponko::joint_axis::linear_x].kind == PONKO_JOINT_FREE && count(slider, PONKO_JOINT_FREE) == 1);
        CHECK(ponko::kinematic_body3d().kind == PONKO_BODY_KINEMATIC);
        CHECK(ponko::kinematic_body().kind == PONKO_BODY_KINEMATIC);
    }

    ponko::entity wall = 0, ball = 0, plain = 0;
    bool asked = false;
    ponko::game("queries", 1, 1)
        .physics3d({0, 0, 0})
        .physics({0, 0})
        .spatial_grid(16)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 1) return;
            asked = true;
            // A ray along +Z meets the wall (4 to 6 m away) and then the ball.
            std::vector<ponko::hit3d> hits;
            ctx.cast_ray3d_all({0, 0, 0}, {0, 0, 1}, 100, hits);
            CHECK(hits.size() == 2);
            CHECK(ponko_entity_bits(hits[0].entity) == wall);
            CHECK(std::fabs(hits[0].distance - 4.0f) < 1e-3f);
            CHECK(ponko_entity_bits(hits[1].entity) == ball);
            CHECK(hits[1].distance > hits[0].distance);
            // A ball swept along +Z touches the wall half its radius early.
            auto swept = ctx.cast_sphere3d({0, 0, 0}, 0.5f, {0, 0, 1}, 100);
            CHECK(swept && std::fabs(swept->distance - 3.5f) < 1e-3f);
            CHECK(!ctx.cast_sphere3d({0, 0, 0}, 0.5f, {0, 1, 0}, 100));
            auto capsule = ctx.cast_capsule3d({0, 0, 0}, 3, 0.5f, {0, 0, 1}, 100);
            CHECK(capsule && std::fabs(capsule->distance - 3.5f) < 1e-3f);
            // A coin on its edge, flat towards the wall: half its height away.
            const float half = std::sqrt(0.5f);
            auto coin = ctx.cast_cylinder3d({0, 0, 0}, 0.2f, 0.5f, {half, 0, 0, half}, {0, 0, 1}, 100);
            CHECK(coin && std::fabs(coin->distance - 3.9f) < 1e-3f);
            // Overlaps: a box around the wall finds it and not the ball.
            std::vector<PonkoEntity> found;
            ctx.overlap_box3d({0, 0, 5}, {4, 4, 4}, {0, 0, 0, 1}, found);
            CHECK(found.size() == 1 && ponko_entity_bits(found[0]) == wall);
            ctx.overlap_cylinder3d({0, 0, 5}, 1, 2, {0, 0, 0, 1}, found);
            CHECK(found.size() == 1 && ponko_entity_bits(found[0]) == wall);
            CHECK(ponko::cylinder_collider(1.2f, 0.4f).shape == PONKO_SHAPE3D_CYLINDER);
            // Masses: the ball has one, a plain entity is no body.
            CHECK(ctx.mass3d(ball) && *ctx.mass3d(ball) > 0);
            CHECK(!ctx.mass3d(plain));
            // The built-in grid sees the 2D transforms, and nothing outside the rectangle.
            std::vector<ponko::grid_hit> cells;
            ctx.spatial_rect({-1, -1}, {1, 1}, cells);
            CHECK(cells.empty());

            // The clock, idle input and cameras of a headless run.
            ctx.set_sim_speed(0.5f);
            CHECK(ctx.sim_speed() == 0.5f);
            throws([&] { ctx.set_sim_speed(-1); });
            CHECK(!ctx.key_released(PONKO_KEY_A) && !ctx.mouse_released(PONKO_MOUSE_LEFT));
            CHECK(ctx.mouse_pos().x == 0 && ctx.mouse_pos().y == 0);
            CHECK(ctx.mouse_wheel().y == 0 && ctx.mouse_motion().x == 0);
            CHECK(!ctx.mouse_captured());
            ctx.capture_mouse(true);
            CHECK(ctx.mouse_captured());
            ctx.capture_mouse(false);
            auto [origin, direction] = ctx.screen_ray(ctx.window_size() * 0.5f);
            auto camera = ctx.camera3d();
            CHECK(origin.x == camera.position.x && origin.y == camera.position.y && origin.z == camera.position.z);
            CHECK(std::fabs(std::sqrt(direction.x * direction.x + direction.y * direction.y + direction.z * direction.z) - 1.0f) < 1e-4f);
            CHECK(ctx.models_drawn() == 0);
            ctx.set_gravity({0, 10});
            ctx.pause_physics();
            CHECK(ctx.is_physics_paused());
            ctx.resume_physics();
            CHECK(!ctx.is_physics_paused());
            ctx.set_gravity3d({0, -1, 0});
            ctx.pause_physics3d();
            CHECK(ctx.is_physics3d_paused() && !ctx.is_physics_paused());
            ctx.resume_physics3d();
            CHECK(!ctx.is_physics3d_paused());
            throws([&] { ctx.set_gravity({NAN, 0}); });
            ctx.warm_render_pipelines(); // nothing to build without a renderer
        })
        .run_headless(3, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            wall = world.spawn(ponko::transform3d_at({0, 0, 5}), ponko::fixed_body3d(), ponko::box_collider({2, 2, 2}));
            ball = world.spawn(ponko::transform3d_at({0, 0, 10}), ponko::dynamic_body3d(), ponko::sphere_collider(0.5f));
            plain = world.spawn(ponko::transform3d_at({30, 0, 0}));
            auto pole = world.spawn(ponko::transform3d_at({50, 0, 0}), ponko::kinematic_body3d(), ponko::capsule_collider3d(1.5f, 0.25f));
            CHECK(world.get<ponko::rigid_body3d>(pole).kind == PONKO_BODY_KINEMATIC);
        });
    CHECK(asked);
}

// Shader, effect and compute files load once, and the same file gives the same handle.
// Hot reload is off for the files that must fail: with it on (the default in
// debug builds of the engine) a file that doesn't compile loads as a stand-in.
static void shader_files() {
    const auto dir = std::filesystem::temp_directory_path();
    const auto surface = dir / "ponko-cpp-wind.wgsl", effect = dir / "ponko-cpp-grey.wgsl", compute = dir / "ponko-cpp-fade.wgsl";
    std::ofstream(surface) << "fn vertex(v: Vertex) -> Vertex { var o = v; o.position.x += material.custom[0].x; return o; }";
    std::ofstream(effect) << "fn effect(p: Pixel) -> vec3<f32> { return vec3<f32>(dot(p.color, vec3<f32>(0.3, 0.6, 0.1))); }";
    std::ofstream(compute) << "fn compute(c: Cell) -> vec4<f32> { return c.value * 0.9; }";
    ponko::game("shaders", 1, 1).hot_reload(false).run_headless(0, [&](ponko::ctx& ctx) {
        auto a = ctx.load_shader(surface.string().c_str());
        CHECK(a.id == ctx.load_shader(surface.string().c_str()).id);
        auto e = ctx.load_effect(effect.string().c_str());
        CHECK(e.id == ctx.load_effect(effect.string().c_str()).id);
        auto c = ctx.load_compute(compute.string().c_str());
        CHECK(c.id == ctx.load_compute(compute.string().c_str()).id);
        throws([&] { ctx.load_shader("no-such-shader.wgsl"); });
        throws([&] { ctx.load_effect(surface.string().c_str()); }); // a surface shader is no effect
        throws([&] { ctx.load_compute("no-such-compute.wgsl"); });
    });
    // With hot reload on, the file that is no effect still gets a handle: a
    // stand-in, reported as failed and watched. A missing file is still an error.
    ponko::game("stand-ins", 1, 1).hot_reload(true).run_headless(0, [&](ponko::ctx& ctx) {
        (void)ctx.load_effect(surface.string().c_str());
        auto shaders = ctx.shader_status();
        CHECK(shaders.size() == 1 && !shaders[0].ok());
        CHECK(shaders[0].info.kind == PONKO_SHADER_EFFECT && shaders[0].info.outcome == PONKO_SHADER_FAILED);
        CHECK(!shaders[0].errors.empty());
        throws([&] { ctx.load_effect("no-such-effect.wgsl"); });
    });
    for (auto& f : {surface, effect, compute}) std::filesystem::remove(f);
}

static void command_barriers() {
    // A system's commands and events reach the next system together, and
    // nothing is applied while the recording system (or its loop) runs.
    // The same with the scheduler off and on: C++ systems always run alone.
    struct Mark { int from; };
    struct Ping { int value; };
    for (bool parallel : {false, true}) {
        std::vector<std::size_t> seen;
        std::size_t pings = 0;
        auto g = ponko::game("t", 1, 1);
        if (parallel) g.parallel_systems();
        auto w = g
            .sim_system([](ponko::ctx& ctx) {
                const std::size_t before = ctx.world().size();
                // A loop can record commands but can't look at the world it is
                // walking, so it never sees a half-applied change.
                ctx.world().each([&](const Mark&) {
                    ctx.spawn_later(Mark{1});
                    throws([&] { (void)ctx.world().size(); });
                });
                CHECK(ctx.world().size() == before);       // pending after the loop
                ctx.spawn_later(Mark{2});
                ctx.send(Ping{7});
                CHECK(ctx.world().size() == before);       // and until the system returns
            }, "recorder")
            .sim_system([&](ponko::ctx& ctx) {
                seen.push_back(ctx.world().size());
                for (const Ping& p : ctx.read<Ping>()) { CHECK(p.value == 7); ++pings; }
            }, "next")
            // A command from setup applies before the first tick.
            .run_headless(3, [](ponko::ctx& ctx) { ctx.spawn_later(Mark{0}); });
        CHECK((seen == std::vector<std::size_t>{3, 7, 15}));
        CHECK(pings == 3);
        CHECK(w.size() == 15);
    }
}

static void command_spawn_ids() {
    // spawn_later returns the new entity at once: later commands of the
    // system can point at it (tests/command_spawn_views.rs in Rust).
    struct Shot { int tick; };
    struct Owner { ponko::entity shot; };
    struct Late { int value; };  // first used inside a loop: registered after it
    std::vector<ponko::entity> lates;
    auto w = ponko::game("t", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            const ponko::entity shot = ctx.spawn_later(Shot{static_cast<int>(ctx.sim_tick())});
            CHECK(!ctx.world().alive(shot));      // reserved, spawned after the system
            ctx.spawn_later(Owner{shot});
            ctx.world().each([&](const Owner&) {
                if (lates.size() < ctx.sim_tick()) lates.push_back(ctx.spawn_later(Late{7}, Shot{-1}));
            });
        })
        .run_headless(3);
    CHECK(w.size() == 3 + 3 + 2);
    std::vector<ponko::entity> shots;
    w.each([&](const Owner& o) { shots.push_back(o.shot); });
    CHECK(shots.size() == 3);
    for (ponko::entity e : shots) CHECK(w.alive(e) && w.get<Shot>(e).tick >= 0);
    CHECK(lates.size() == 2);
    for (ponko::entity e : lates) CHECK(w.get<Late>(e).value == 7 && w.get<Shot>(e).tick == -1);
}

static void declared_access() {
    // A system declares what it reads and writes; debug builds of the
    // library stop the game if it uses anything else (tests/system_access.rs).
    struct Score { int value; };
    auto mover = ponko::access().write<Pos>().read<Vel>().read_service(ponko::service::time);
    auto scorer = ponko::access().write_resource<Score>().read_events<Died>();
    auto killer = ponko::access().read<Hp>().send_events<Died>().commands();
    CHECK(mover.conflicts_before(scorer) == 0);
    // The scorer would see the killer's events and applied commands.
    CHECK(killer.conflicts_before(scorer) == 2);
    CHECK(scorer.conflicts_before(killer) == 0);
    CHECK(scorer.conflicts_before(killer, false) == 2);
    ponko::access copy = killer;
    CHECK(copy.conflicts_before(scorer) == 2);
    copy = mover;
    CHECK(copy.conflicts_before(mover) == 1);
    int scored = 0;
    auto g = ponko::game("t", 1, 1);
    g.add(ponko::phase::after_physics, mover, [](ponko::ctx& ctx) {
         ctx.world().each([](Pos& p, const Vel& v) { p.x += v.x; });
     }, "mover")
     .add(ponko::phase::after_physics, killer, [](ponko::ctx& ctx) {
         ctx.world().each([&](ponko::entity e, const Hp& hp) {
             if (hp.value <= 0) { ctx.send(Died{e, ctx.sim_tick()}); ctx.despawn_later(e); }
         });
     }, "killer")
     .add(ponko::phase::after_physics, scorer, [&](ponko::ctx& ctx) {
         scored += static_cast<int>(ctx.read<Died>().size());
     }, "scorer");
    const std::string report = g.access_report();
    CHECK(report.find("mover + killer: could run together") == std::string::npos);
    CHECK(report.find("mover + killer: no conflict, but a `Ctx` system stays sequential") != std::string::npos);
    CHECK(report.find("killer + scorer: conflict on events") != std::string::npos);
    // With the scheduler on, C++ systems keep running one at a time: they take the whole ctx.
    g.parallel_systems();
    const std::string plan = g.schedule_plan();
    CHECK(plan.find("  mover (alone: takes `&mut Ctx`)") != std::string::npos);
    CHECK(plan.find("  scorer (alone: takes `&mut Ctx`)") != std::string::npos);
    auto w = g.run_headless(2, [](ponko::ctx& ctx) {
        ctx.world().set_resource(Score{0});
        ctx.world().spawn(Pos{0, 0}, Vel{1, 0});
        ctx.world().spawn(Hp{0});
    });
    CHECK(scored == 1);
    CHECK(w.size() == 1);
}

// Action ids, input scenarios, asset sources, resource_scope and the try_ loaders (#262).
static ponko::action_map jump_map() {
    ponko::action_map map;
    map.set("jump", ponko::action::button({ponko::action_binding::key(PONKO_KEY_SPACE)}));
    return map;
}
static void native_coverage() {
    // Action ids: resolve once, query without the name.
    ponko::game("ids", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ctx.set_actions(jump_map());
        const auto jump = ctx.action_id("jump");
        CHECK(!jump.is_none() && jump != ponko::action_id::none());
        throws_kind([&] { ctx.action_id("fly"); }, PONKO_ERROR_NOT_FOUND);
        auto [again] = ctx.action_ids({"jump"});
        CHECK(again == jump);
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_SPACE, true));
        CHECK(ctx.action_down(jump) && ctx.action_pressed(jump) && !ctx.action_released(jump));
        CHECK(ctx.action_axis(jump) == 0 && !ctx.action_down(ponko::action_id::none()));

        // Pressed this frame: a rebinding screen binds the answer directly (Space went down above).
        ctx.feed_input(ponko::input_event::button(ponko::gamepad{1}, PONKO_GAMEPAD_WEST, true));
        const auto fresh = ctx.pressed_this_frame();
        CHECK(fresh.size() == 2 && fresh[0].is_key() && fresh[0].key() == PONKO_KEY_SPACE);
        CHECK(fresh[1].is_gamepad_button() && fresh[1].pad().slot == 1 && fresh[1].button() == PONKO_GAMEPAD_WEST);
        auto rebound = ctx.actions();
        rebound.set("jump", ponko::action::button({fresh[1].binding()}));
        ctx.set_actions(rebound);
        CHECK(ctx.action_down("jump"));
        throws_kind([&] { ctx.pressed_this_frame(-1.0f); }, PONKO_ERROR_INVALID);

        // try_ loaders: the error says what and where.
        auto missing = ctx.try_load_texture("no/such.png");
        CHECK(!missing && missing.kind() == PONKO_ERROR_NOT_FOUND);
        CHECK(missing.error().path() == "no/such.png");
        CHECK(std::string(ponko::kind_name(missing.kind())) == "not found");
        CHECK(missing.value_or(ponko::texture{}).id == 0);
        CHECK(!ctx.try_load_font("no/such.ttf") && !ctx.try_load_sound("no/such.ogg"));
        CHECK(!ctx.try_load_stream("no/such.ogg") && !ctx.try_load_mesh("no/such.glb"));
        CHECK(!ctx.try_load_material("no/such.json") && !ctx.try_load_sprite_material("no/such.json"));
        bool thrown = false;
        try { ctx.load_texture("no/such.png"); } catch (const ponko::error& e) {
            thrown = e.kind() == PONKO_ERROR_NOT_FOUND && e.path() == "no/such.png";
        }
        CHECK(thrown);

        // Image limits: the game's, and one picture's own.
        {
            const std::vector<std::uint8_t> pixel = {
                137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196,
                137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0,
                0, 73, 69, 78, 68, 174, 66, 96, 130};
            CHECK(ctx.image_limits() == std::make_pair(std::uint32_t{16384}, std::uint64_t{512} << 20));
            auto fits = ctx.try_decode_texture(pixel, "pixel.png", 1, 4);
            CHECK(fits && fits.value().width == 1);
            auto past = ctx.try_decode_texture(pixel, "pixel.png", 1, 3); // 4 bytes of RGBA8 against 3
            CHECK(!past && past.kind() == PONKO_ERROR_LIMIT && past.error().path() == "pixel.png");
            CHECK(std::string(past.error().what()).find("1 pixels a side, 3 bytes") != std::string::npos);
            CHECK(ctx.image_limits().first == 16384); // the game's own limits are untouched
            ctx.set_image_limits(2048, 8u << 20);
            CHECK(ctx.image_limits() == std::make_pair(std::uint32_t{2048}, std::uint64_t{8} << 20));
            ctx.set_image_limits(16384, std::uint64_t{512} << 20);
            throws_kind([&] { ctx.set_image_limits(0, 4); }, PONKO_ERROR_INVALID);
            auto junk = ctx.try_decode_texture(std::vector<std::uint8_t>{1, 2, 3}, "x.png", 64, 1024);
            CHECK(!junk && junk.kind() == PONKO_ERROR_DECODE);

            // A source with limits of its own: its picture is refused, the game's own loads.
            ctx.add_asset_source(ponko::memory_source("mods").with("mod.png", pixel));
            ctx.add_asset_source(ponko::memory_source("own").with("own.png", pixel));
            CHECK(!ctx.source_image_limits("mods"));
            ctx.set_source_image_limits("mods", 1, 3);
            CHECK(ctx.source_image_limits("mods") == std::make_optional(std::make_pair(std::uint32_t{1}, std::uint64_t{3})));
            auto modded = ctx.try_load_texture("mod.png");
            CHECK(!modded && modded.kind() == PONKO_ERROR_LIMIT);
            CHECK(std::string(modded.error().what()).find("asset source \"mods\"") != std::string::npos);
            CHECK(ctx.try_load_texture("own.png"));
            ctx.clear_source_image_limits("mods");
            CHECK(!ctx.source_image_limits("mods"));
            CHECK(ctx.try_load_texture("mod.png"));
            throws_kind([&] { ctx.set_source_image_limits("", 4, 4); }, PONKO_ERROR_INVALID);
        }

        // Asset sources, then your own decoder.
        ctx.add_asset_source(ponko::memory_source("embedded").with("level.txt", std::string("##.")).with("bytes.bin", {1, 2, 3}));
        CHECK(ctx.load_asset_with("bytes.bin", [](const std::uint8_t* data, std::size_t len) { return len == 3 && data[2] == 3; }));
        int asked = 0;
        ctx.add_asset_source("generated", [&](const char* name) -> std::optional<std::vector<std::uint8_t>> {
            ++asked;
            if (std::string(name) != "blob.bin") return std::nullopt;
            return std::vector<std::uint8_t>{1, 2, 3, 4};
        });
        auto walls = ctx.load_asset_with("level.txt", [](const std::uint8_t* data, std::size_t len) {
            return std::count(data, data + len, '#');
        });
        CHECK(walls == 2);
        CHECK(ctx.load_asset_with("blob.bin", [](const std::uint8_t*, std::size_t len) { return len; }) == 4);
        CHECK(asked >= 1);
        throws_kind([&] { ctx.load_asset_with("missing.bin", [](const std::uint8_t*, std::size_t) { return 0; }); },
                    PONKO_ERROR_NOT_FOUND);
        throws([&] { ctx.load_asset_with("level.txt", [](const std::uint8_t*, std::size_t) -> int { throw std::runtime_error("bad"); }); });
    });

    // resource_scope: the resource and the world, lent together.
    ponko::world w;
    w.set_resource(game::Score{1, 2});
    auto red = w.resource_scope<game::Score>([](ponko::world_view& world, game::Score& score) {
        CHECK(!world.try_resource<game::Score>());  // lent out
        score.red += 41;
        return score.red;
    });
    CHECK(red == 42 && w.resource<game::Score>().red == 42);
    w.resource_scope<game::Score>([](ponko::world_view& world, game::Score&) { world.set_resource(game::Score{0, 0}); });
    CHECK(w.resource<game::Score>().red == 42);  // the original wins
    throws([&] { w.resource_scope<game::Score>([](ponko::world_view&, game::Score&) { throw std::runtime_error("scope"); }); });
    CHECK(w.resource<game::Score>().red == 42);
    throws_kind([&] { w.resource_scope<game::Tuning>([](ponko::world_view&, game::Tuning&) {}); }, PONKO_ERROR_NOT_FOUND);

    // Input scenarios: Space held on ticks 2-4, checked through the action.
    using ponko::scenario_check;
    ponko::input_scenario s;
    s.at(2, ponko::input_event::key(PONKO_KEY_SPACE, true))
        .at(5, ponko::input_event::key(PONKO_KEY_SPACE, false))
        .expect(2, scenario_check::action("jump").pressed(true).down(true))
        .expect(5, scenario_check::action("jump").down(false).released(true))
        .expect(5, scenario_check::resource("game::Score", "/red", "3"))
        .named("jump").duration(6).release_when_done();
    CHECK(s.ticks() == 6 && s.step_count() == 5);
    auto copy = ponko::input_scenario::from_json(s.to_json());
    CHECK(copy.to_json() == s.to_json());
    throws_kind([] { ponko::input_scenario::from_json("{"); }, PONKO_ERROR_JSON);
    auto run = ponko::game("scenario", 1, 1).run_headless_scenario(copy, [](ponko::ctx& ctx) {
        ctx.set_actions(jump_map());
        auto world = ctx.world();
        world.set_resource(game::Score{3, 0});
        world.reflect_resource<game::Score>({ponko::field("red", &game::Score::red), ponko::field("blue", &game::Score::blue)});
    });
    CHECK(run.report.passed() && run.report.checks_passed == 3 && run.report.inputs_applied == 2);
    CHECK(run.world.scenario_report() && run.world.scenario_report_json().find("\"passed\"") != std::string::npos);
    ponko::world fresh;
    CHECK(!fresh.scenario_report() && fresh.scenario_report_json().empty());
    // Started and cancelled from a system.
    bool started = false, cancelled = false;
    ponko::game("live", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 0) { ctx.start_scenario(ponko::input_scenario().duration(10)); started = true; }
            if (ctx.sim_tick() == 2) cancelled = ctx.cancel_scenario();
        })
        .run_headless(3);
    CHECK(started && cancelled);
    // Live input recorded from a system: it starts on the next tick.
    std::optional<ponko::input_scenario> recorded;
    bool none_after = false;
    ponko::game("record", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 0) ctx.start_input_recording();
            if (ctx.sim_tick() == 2) ctx.feed_input(ponko::input_event::key(PONKO_KEY_SPACE, true));
            if (ctx.sim_tick() == 4) {
                recorded = ctx.stop_input_recording();
                none_after = !ctx.stop_input_recording();
            }
        })
        .run_headless(5);
    CHECK(recorded && none_after && recorded->ticks() == 4 && recorded->step_count() == 1);
    CHECK(recorded->to_json().find("\"tick\":1") != std::string::npos);
}

// The small wrappers added for full C coverage: defaults, math and mesh data.
static void wrapper_coverage() {
    // Query cache policies: the default a world starts with, and off.
    ponko::world w;
    const auto start = w.query_cache_policy();
    const auto defaults = ponko::query_cache_policy_default();
    CHECK(start.min_archetypes == defaults.min_archetypes && start.max_signatures == defaults.max_signatures);
    const auto off = ponko::query_cache_policy_off();
    w.set_query_cache_policy(off);
    CHECK(w.query_cache_policy().max_signatures == off.max_signatures);
    w.spawn(Pos{1, 2});
    CHECK(w.count<Pos>() == 1 && w.query_cache_stats().indexed == 0);

    // Quaternions: identity, and the inline operators agree with the C math.
    const ponko::quat id = ponko::quat_identity();
    CHECK(id.x == 0 && id.y == 0 && id.z == 0 && id.w == 1);
    const ponko::quat turn = ponko::quat_from_rotation_y(1.0f), tilt = ponko::quat_from_rotation_x(0.5f);
    const ponko::quat both = turn * tilt, c_both = ponko_quat_mul(turn, tilt);
    CHECK(std::fabs(both.x - c_both.x) < 1e-6f && std::fabs(both.w - c_both.w) < 1e-6f);
    const ponko::vec3 v = turn * ponko::vec3{1, 0, 0}, c_v = ponko_quat_rotate(turn, {1, 0, 0});
    CHECK(std::fabs(v.x - c_v.x) < 1e-6f && std::fabs(v.z - c_v.z) < 1e-6f);
    CHECK(id * ponko::vec3{1, 2, 3} == (ponko::vec3{1, 2, 3}));
    CHECK(ponko::bits(ponko::entity_of(0x0000000500000007ull)) == ponko_entity_bits(ponko::entity_of(0x0000000500000007ull)));

    // Tyres: the usual curves are what a new wheel has.
    const auto forward = ponko::friction_curve_forward(), sideways = ponko::friction_curve_sideways();
    CHECK(forward.extremum_slip == 0.4f && forward.extremum_value == 1.0f && forward.asymptote_value == 0.5f);
    CHECK(sideways.extremum_slip == 0.2f && sideways.asymptote_value == 0.75f);
    const auto w3 = ponko::wheel({0, 0, 0}, 0.3f);
    CHECK(w3.forward_friction.asymptote_slip == forward.asymptote_slip);
    CHECK(w3.sideways_friction.asymptote_slip == sideways.asymptote_slip);
    CHECK(ponko::evaluate(forward, forward.extremum_slip) == forward.extremum_value * forward.stiffness);

    // Collision groups: everything, as a new collider has.
    const auto all = ponko::collision_groups_all();
    CHECK(all.memberships == UINT32_MAX && all.filter == UINT32_MAX);
    const auto ball = ponko::sphere_collider(1);
    CHECK(ball.groups.memberships == all.memberships && ball.groups.filter == all.filter);

    // World text: the C++ defaults are the engine's.
    const ponko::text3d text("hi");
    const PonkoText3D c_text = ponko_text3d_default();
    CHECK(text.size == c_text.size && text.outline_width == c_text.outline_width && text.softness == c_text.softness);
    CHECK(static_cast<std::uint32_t>(text.align) == static_cast<std::uint32_t>(c_text.align));
    CHECK(text.billboard == c_text.billboard && text.color.a == c_text.color.a && text.outline.a == c_text.outline.a);

    // Morph targets: count them, then clear them (frames go with them).
    auto sheet = ponko::mesh_data::plane(1.0);
    CHECK(sheet.morph_target_count() == 0);
    sheet.add_morph_target({"dent", std::vector<ponko::vec3>(4, {0, 0, -0.5f}), {}});
    sheet.add_morph_target({"tip", std::vector<ponko::vec3>(4), {}});
    sheet.add_morph_frame(0, 1, 1.0f);
    CHECK(sheet.morph_target_count() == 2);
    sheet.clear_morph_targets();
    CHECK(sheet.morph_target_count() == 0);
    sheet.add_morph_target({"again", std::vector<ponko::vec3>(4), {}});
    sheet.add_morph_frame(0, 0, 1.0f); // channel 0 is empty again, so this frame is its first
    CHECK(sheet.morph_target_count() == 1);
}

// Headless frames: a form typed into and clicked by node name.
static void headless_frames_ui() {
    using ponko::scenario_check;
    ponko::input_scenario s;
    s.type_text(2, "form.name", "Ada")
        .expect(2, scenario_check::ui("form.name").exists(true).shown(true).focused(true).text("Ada"))
        .click(4, "form.ok")
        .expect(4, scenario_check::ui("form").shown(false))
        .duration(6);
    int closed = 0;
    auto run = ponko::game("c++ frames", 640, 480)
                   .headless_frames(true)
                   .system([&](ponko::ctx& ctx) {
                       auto ui = ctx.ui_retained();
                       auto clicked = ui.take_click();
                       if (clicked && clicked == ui.find("form.ok")) {
                           ui.pop_screen();
                           ++closed;
                       }
                   })
                   .run_headless_scenario(s, [](ponko::ctx& ctx) {
                       namespace u = ponko::ui;
                       auto ui = ctx.ui_retained();
                       auto root = ui.add_panel(u::none, u::fill());
                       ui.set_name(root, "form");
                       ui.set_name(ui.add_text_input(root, "", u::fixed(200, 30)), "form.name");
                       ui.set_name(ui.add_button(root, "OK", u::fixed(200, 30)), "form.ok");
                       CHECK(!ui.is_shown(root));
                       ui.push_screen(root);
                       CHECK(ui.is_shown(root));
                   });
    CHECK(run.report.passed() && run.report.inputs_applied == 2 && closed == 1);
}

static void state_huds() {
    enum class screen : std::uint32_t { title, playing };
    int up = 0, frames = 0;
    ponko::game("c++ state hud", 800, 600).state(screen::title).state_hud(screen::playing, "menus/hud.json")
        .headless_frames(true)
        .add(ponko::phase::after_physics, [](ponko::ctx& ctx) { if (ctx.sim_tick() == 3) ctx.set_state(screen::playing); })
        .system([&](ponko::ctx& ctx) { ++frames; up += ctx.ui_retained().file_screen("menus/hud.json").has_value(); })
        .run_headless(8);
    CHECK(up > 0 && up < frames);
}

static void levels_and_tilemaps() {
    const auto file = std::filesystem::temp_directory_path() / "ponko-cpp-level-list.ldtk";
    std::ofstream(file) << R"({"jsonVersion":"1.5.3","levels":[{"identifier":"Start","iid":"start-id","worldX":12,"worldY":20,"pxWid":40,"pxHei":60}]})";
    ponko::game("c++ levels", 1, 1).physics({0, 700}).run_headless(0, [&](ponko::ctx& ctx) {
        const auto levels = ponko::ldtk_levels(ctx, file.string().c_str());
        CHECK(levels.size() == 1 && levels[0].iid == "start-id" && levels[0].width == 40);
        ponko::level_options options;
        options.solid = {"Ground"};
        options.z = 2.0f;
        const ponko::entity root = ponko::spawn_level(ctx, "levels/meadow.tmx", {0, 0}, options);
        CHECK(ponko::level_property_json(ctx, root, "title") == "\"Meadow\"");
        throws_kind([&] { (void)ponko::level_property_json(ctx, root, "missing"); }, PONKO_ERROR_NOT_FOUND);
        auto world = ctx.world();
        int coins = 0, bodies = 0;
        ponko::entity ground = 0, start = 0;
        for (ponko::entity e : ponko::level_entities(ctx, root)) {
            if (world.try_get<ponko::rigid_body>(e)) ++bodies;
            try {
                const ponko::level_object o = ponko::level_object_of(ctx, e);
                const std::string cls = ponko::level_object_class(ctx, e);
                if (cls == "Coin") { ++coins; CHECK(o.has_tile && o.shape == PONKO_LEVEL_SHAPE_RECT); }
                if (cls == "Spawn") { start = e; CHECK(o.shape == PONKO_LEVEL_SHAPE_POINT && o.position.x == 48.0f); }
                CHECK(ponko::level_object_layer(ctx, e) == "Objects");
                continue;
            } catch (const ponko::error&) {}
            if (ground == 0) ground = e;
        }
        CHECK(coins == 6 && bodies > 0 && start != 0);
        // Its walls as a grid; another one can take its place.
        ponko::nav_grid nav = ponko::nav_grid::bake_level(ctx, {{0, 0}, {160, 80}}, 8.0f, 3.0f);
        CHECK(nav.width() == 20 && nav.height() == 10 && nav.cell_size() == 8.0f);
        nav = ponko::nav_grid::bake_level(ctx, {{-16, 0}, {640, 640}}, 16.0f, 3.0f);
        CHECK(nav.width() == 41 && nav.origin().x == -16.0f && nav.walkable({48, 8}));
        int walls = 0;
        for (std::uint32_t y = 0; y < nav.height(); ++y) for (std::uint32_t x = 0; x < nav.width(); ++x) walls += nav.cost(x, y) == ponko::nav_grid::wall;
        CHECK(walls > 0);
        throws([&] { (void)ponko::nav_grid::bake_level(ctx, {{0, 0}, {0, 80}}, 8.0f, 3.0f); });
        CHECK(ponko::level_object_name(ctx, start) == "Start");
        throws([&] { (void)ponko::level_object_of(ctx, root); });

        // A map built in code: autotile, flips, animation, parallax, solid rectangles.
        const ponko::entity map = world.spawn(ponko::transform_at({0, 0}));
        auto tiles = world.add_tilemap(map, world.tilemap(ground).style().sheet, 4, 3);
        ponko::autotile_rule rule;
        for (std::uint16_t i = 0; i < 16; ++i) rule.frames.push_back(i);
        rule.outside_filled = false;
        std::vector<bool> filled(12, false);
        filled[1 * 4 + 1] = filled[1 * 4 + 2] = true;
        ponko::tilemap_autotile(ctx, map, rule, filled);
        CHECK(tiles.get(1, 1) == std::uint16_t(2) && tiles.get(2, 1) == std::uint16_t(8) && !tiles.get(0, 0));
        throws([&] { ponko::tilemap_autotile(ctx, map, rule, std::vector<bool>(11, true)); });
        CHECK(!tiles.get(0, 0));
        ponko::tilemap_paint_autotile(ctx, map, rule, 1, 0, true);
        CHECK(tiles.get(1, 0) == std::uint16_t(4) && tiles.get(1, 1) == std::uint16_t(3));
        ponko::tilemap_set_flipped(ctx, map, 3, 2, 5, PONKO_TILE_FLIP_X | PONKO_TILE_FLIP_DIAGONAL);
        CHECK(ponko::tilemap_flip(ctx, map, 3, 2) == (PONKO_TILE_FLIP_X | PONKO_TILE_FLIP_DIAGONAL) && tiles.get(3, 2) == std::uint16_t(5));
        world.tilemap(map).set(3, 2, 6);
        CHECK(ponko::tilemap_flip(ctx, map, 3, 2) == 0);
        ponko::tilemap_animate(ctx, map, 5, {{5, 0.2f}, {6, 0.2f}});
        ponko::tilemap_set_parallax(ctx, map, {0.5f, 0.5f}, {10, 10});
        const auto rects = ponko::tilemap_solid_rects(ctx, map, {2, 3, 4, 8});
        CHECK(rects.size() == 2);
        CHECK(ponko::tilemap_spawn_colliders(ctx, map, {2, 3, 4, 8}) == 2);
        CHECK(ponko::tilemap_spawn_one_way_colliders(ctx, map, {2, 3, 8}) == 1);

        // Saves leave the level out; a game's entity is saved unless left out.
        CHECK(!world.saved(root) && !world.saved(ground) && world.saved(map));
        world.set_saved(map, false);
        CHECK(!world.saved(map));
        world.set_saved(map, true);
        ponko::level_options after_load = options;
        after_load.without_saved_objects = true; // meadow has no prefab objects: all of it again
        const ponko::entity again = ponko::spawn_level(ctx, "levels/meadow.tmx", {0, 0}, after_load);
        CHECK(ponko::level_entities(ctx, again).size() == ponko::level_entities(ctx, root).size());
        CHECK(ponko::despawn_level(ctx, again));

        CHECK(ponko::despawn_level(ctx, root));
        CHECK(!ponko::despawn_level(ctx, root));
        throws([&] { (void)ponko::spawn_level(ctx, "levels/nowhere.tmx", {0, 0}); });

        // A glTF level that is left comes back.
        const ponko::transform3d at = ponko::transform3d_at({1, 0, 0});
        const ponko::entity yard = ponko::enter_level3d(ctx, "levels/courtyard.gltf", at);
        CHECK(ponko::enter_level3d(ctx, "levels/courtyard.gltf", at) == yard);
        CHECK(ponko::leave_level(ctx, yard) && !world.alive(yard));
        CHECK(ponko::enter_level3d(ctx, "levels/courtyard.gltf", at, {}, "other") != 0);
        throws([&] { world.set_level(yard, 0); });

        // What an id in a level's file is now.
        const ponko::entity ids = ponko::spawn_scene(ctx, "levels/cave.json", {0, 0});
        const auto parts = ponko::scene_entities(ctx, ids);
        CHECK(!parts.empty() && !ponko::scene_entity(ctx, ids, 987654));
        bool named = false;
        for (std::uint64_t id = 0; id < 64 && !named; ++id) named = ponko::scene_entity(ctx, ids, id) == parts[0];
        CHECK(named);
        world.despawn(parts[0]);
        CHECK(ponko::scene_entities(ctx, ids).size() < parts.size());
        CHECK(ponko::despawn_level(ctx, ids));
        throws([&] { ponko::scene_entity(ctx, ids, 0); });

        // A level file beside what is there.
        for (const ponko::entity cave : {ponko::spawn_scene_transform2d(ctx, "levels/cave.json", ponko::transform_at({100, 0})),
                                         ponko::spawn_scene3d(ctx, "levels/cave.json", at)}) {
            CHECK(world.count<ponko::attached>() > 0 && ponko::despawn_level(ctx, cave));
        }
        CHECK(world.count<ponko::attached>() == 0);
        throws([&] { ponko::spawn_scene(ctx, "levels/nowhere.json", {0, 0}); });

        // One level at a time, as it was left, until a new game.
        const auto count = [&] { return ponko::scene_entities(ctx, *ponko::entered_level(ctx, "levels/cave.json")).size(); };
        ponko::go_to_level(ctx, "levels/cave.json");
        const std::size_t all = count();
        world.despawn(ponko::scene_entities(ctx, *ponko::entered_level(ctx, "levels/cave.json")).back());
        ponko::go_to_level(ctx, "levels/rooms.json");
        CHECK(!ponko::entered_level(ctx, "levels/cave.json") && ponko::remembers_level(ctx, "levels/cave.json"));
        ponko::go_to_level(ctx, "levels/cave.json");
        CHECK(count() < all);
        throws([&] { ponko::go_to_level(ctx, "levels/nowhere.json"); });
        ponko::forget_levels(ctx);
        CHECK(!ponko::entered_level(ctx, "levels/cave.json"));
        ponko::go_to_level(ctx, "levels/cave.json");
        CHECK(count() == all);
    });
    std::filesystem::remove(file);
}

// Work for every level that begins, whichever way the player got there.
static void levels_that_begin() {
    std::vector<std::string> told;
    ponko::game("c++ levels", 1, 1)
        .on_level([&told](ponko::ctx& ctx, const ponko::level_began& level) {
            CHECK(!level.root || ctx.world().alive(*level.root));
            told.push_back(level.path + (level.why == PONKO_LEVEL_LOADED ? " loaded" :
                                         level.why == PONKO_LEVEL_CAME_BACK ? " again" : " entered"));
        })
        .sim_system([](ponko::ctx& ctx) {
            switch (ctx.sim_tick()) {
            case 1: ponko::go_to_level(ctx, "levels/rooms.json"); break;
            case 2: ponko::go_to_level(ctx, "levels/cave.json"); break;
            case 3: ponko::go_to_level(ctx, "levels/rooms.json"); break;
            default: break;
            }
        })
        .run_headless(5, [](ponko::ctx& ctx) { ctx.load_scene("levels/cave.json"); });
    CHECK((told == std::vector<std::string>{"levels/cave.json loaded", "levels/rooms.json entered",
                                            "levels/cave.json entered", "levels/rooms.json again"}));
}

// Bindings that say how a button is pressed, and what a text field of the game's own asks.
static void presses_and_carets() {
    ponko::game("c++ presses", 1, 1).resizable(false).run_headless(0, [](ponko::ctx& ctx) {
        using binding = ponko::action_binding;
        ponko::action_map map;
        map.button("save", {binding::key(PONKO_KEY_S).with(PONKO_KEY_LEFT_CTRL)});
        map.button("dash", {binding::key(PONKO_KEY_D).twice()});
        map.button("open", {binding::key(PONKO_KEY_E).held(0.5f)});
        ctx.set_actions(map);
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_S, true));
        CHECK(!ctx.action_down("save"));
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_LEFT_CTRL, true));
        CHECK(ctx.action_down("save"));
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_D, true));
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_E, true));
        CHECK(!ctx.action_down("dash") && !ctx.action_down("open"));
        // What was bound comes back as it was.
        const auto now = ctx.actions();
        const auto open = now.get("open")->bindings[0], save = now.get("save")->bindings[0];
        CHECK(open.press == PONKO_PRESS_HELD && open.press_seconds == 0.5f && now.get("dash")->bindings[0].press == PONKO_PRESS_TWICE);
        CHECK(save.together && save.with_kind == PONKO_ACTION_KEY && save.with_first == std::uint32_t(PONKO_KEY_LEFT_CTRL));
        // Each player's copy asks that player's controller for both buttons.
        const auto both = ponko::action::button({binding(PONKO_GAMEPAD_SOUTH).with(PONKO_GAMEPAD_EAST)}).for_pad(ponko::gamepad{1});
        CHECK(both.bindings[0].pad == 1 && both.bindings[0].with_pad == 1);
        throws([&] { ponko::action_map m; m.set("walk", ponko::action::axis({binding(PONKO_GAMEPAD_LEFT_STICK_X).twice()})); });

        const ponko::font f{};
        const float end = ctx.text_caret("caret", f, 16, 5);
        CHECK(ctx.text_caret("caret", f, 16, 0) == 0 && end > 0);
        CHECK(ctx.text_index_at("caret", f, 16, -5) == 0 && ctx.text_index_at("caret", f, 16, end + 50) == 5);
        CHECK(ctx.text_index_at("caret", f, 16, ctx.text_caret("caret", f, 16, 2)) == 2);
    });
}

static void gltf_scenes() {
    ponko::game("c++ gltf scenes", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        const ponko::entity root = ponko::spawn_gltf(ctx, "levels/courtyard.gltf", ponko::transform3d_at({10, 0, 0}));
        auto world = ctx.world();
        const ponko::entity door = ponko::gltf_node(ctx, root, "Gate/Door").value();
        CHECK(world.get<ponko::transform3d>(door).position.x == 10.0f);
        CHECK(world.parent(door) == ponko::gltf_node(ctx, root, "Gate"));
        CHECK(ponko::gltf_node_extras(ctx, door) == "{\"door\":\"north\",\"ponko:collider\":\"box\"}");
        CHECK(ponko::gltf_play(ctx, door, "open", ponko::gltf_how::once, 2) && ponko::gltf_clip(ctx, door)->speed == 2);
        CHECK(ponko::gltf_stop(ctx, door) && !ponko::gltf_clip(ctx, door)->playing);
        CHECK(!ponko::gltf_play(ctx, door, "close") && !ponko::gltf_clip(ctx, ponko::gltf_node(ctx, root, "Start").value()));
        CHECK(ponko::spawn_point_name(ctx, ponko::gltf_node(ctx, root, "Start").value()) == "player");
        CHECK(!ponko::gltf_node(ctx, root, "Nowhere"));
        throws_kind([&] { (void)ponko::spawn_point_name(ctx, door); }, PONKO_ERROR_NOT_FOUND);
        throws_kind([&] { (void)ponko::gltf_node_extras(ctx, root); }, PONKO_ERROR_NOT_FOUND);
        throws_kind([&] { (void)ponko::spawn_gltf(ctx, "levels/nowhere.gltf", ponko::transform3d_at({0, 0, 0})); },
                    PONKO_ERROR_NOT_FOUND);
        const ponko::entity again = ponko::spawn_gltf(ctx, "levels/courtyard.gltf", ponko::transform3d_at({0, 0, 0}), true);
        CHECK(ponko::despawn_gltf(ctx, again));
        CHECK(ponko::despawn_gltf(ctx, root));
        CHECK(!ponko::despawn_gltf(ctx, root));
        CHECK(!ponko::gltf_node(ctx, root, "Start"));
    });
}

// glTF light units and HDR environments: a file's lights placed with an EV100, one light of our own, and the
// scene's environment from a panorama, six faces or the studio.
static std::string flat_hdr(int width, int height) {
    std::string file = "#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y " + std::to_string(height) + " +X " + std::to_string(width) + "\n";
    for (int i = 0; i < width * height; ++i) file += std::string("\x80\x80\x80\x82", 4);
    return file;
}

static void scene_lighting() {
    ponko::game("c++ scene lighting", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        const ponko::transform3d origin = ponko::transform3d_at({0, 0, 0});
        const std::size_t before = ctx.world().size();
        const std::vector<ponko::entity> lamps = ctx.light_gltf("levels/courtyard.gltf", origin, 8.0f);
        CHECK(lamps.size() == 1 && ctx.world().size() == before + 1);
        CHECK(std::fabs(ctx.world().get<ponko::point_light3d>(lamps[0]).intensity - 2000.0f / (1.2f * 256.0f)) < 0.01f);
        CHECK(ctx.post().tonemap == 4);
        CHECK(ctx.has_environment()); // the preview's studio
        throws_kind([&] { (void)ctx.light_gltf("levels/nowhere.gltf", origin, 8.0f); }, PONKO_ERROR_NOT_FOUND);

        ponko::model_light sun = ponko::model_light_default();
        CHECK(sun.kind == PONKO_MODEL_LIGHT_POINT);
        sun.kind = PONKO_MODEL_LIGHT_SUN;
        sun.sun_intensity = 512.0f;
        CHECK(!ctx.place_light_exposed(sun, origin, 9.0f)); // the scene's sun spawns nothing
        CHECK(std::fabs(ctx.lighting().sun_intensity - 512.0f / (1.2f * 512.0f)) < 1e-4f);
        ponko::model_light lamp = ponko::model_light_default();
        lamp.point.intensity = 2.0f;
        const auto placed = ctx.place_light_exposed(lamp, ponko::transform3d_at({10, 0, 0}), 2.0f);
        CHECK(placed && std::fabs(ctx.world().get<ponko::point_light3d>(*placed).intensity - 2.0f * 683.0f / (1.2f * 4.0f)) < 0.01f);

        ctx.add_asset_source(ponko::memory_source("environments").with("sky.hdr", flat_hdr(4, 2)).with("face.hdr", flat_hdr(2, 2)));
        ctx.clear_environment();
        CHECK(!ctx.has_environment());
        throws_kind([&] { ctx.load_environment("face.hdr"); }, PONKO_ERROR_INVALID); // not 2:1
        throws_kind([&] { ctx.load_environment("nowhere.hdr"); }, PONKO_ERROR_NOT_FOUND);
        CHECK(!ctx.has_environment());
        ctx.load_environment("sky.hdr");
        CHECK(ctx.has_environment());
        ctx.clear_environment();
        ctx.load_environment_cube({"face.hdr", "face.hdr", "face.hdr", "face.hdr", "face.hdr", "face.hdr"});
        CHECK(ctx.has_environment());
        throws_kind([&] { ctx.load_environment_cube({"face.hdr", "face.hdr", "sky.hdr", "face.hdr", "face.hdr", "face.hdr"}); },
                    PONKO_ERROR_INVALID);
        ctx.clear_environment();
        ctx.set_studio_environment();
        CHECK(ctx.has_environment());
    });
}

// What a glTF file places besides its meshes: lights and cameras, by name.
static void model_lights_and_cameras() {
    const std::string stage = R"({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1,2,3]}],
        "extensionsUsed":["KHR_lights_punctual"],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],
        "buffers":[{"byteLength":60,"uri":"data:application/octet-stream;base64,AAAAwAAAAAAAAABAAAAAQAAAAAAAAABAAAAAQAAAAAAAAADAAAAAwAAAAAAAAADAAAABAAIAAAACAAMA"}],
        "bufferViews":[{"buffer":0,"byteLength":48},{"buffer":0,"byteOffset":48,"byteLength":12}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-2,0,-2],"max":[2,0,2]},
            {"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}],
        "extensions":{"KHR_lights_punctual":{"lights":[{"type":"point","intensity":683},{"type":"directional","intensity":4}]}},
        "cameras":[{"type":"perspective","perspective":{"yfov":0.5,"znear":0.2,"zfar":80}}],
        "nodes":[{"name":"Lantern","translation":[1,2,3],"extensions":{"KHR_lights_punctual":{"light":0}}},
                 {"name":"Sun","extensions":{"KHR_lights_punctual":{"light":1}}},
                 {"name":"Shot","translation":[0,1,5],"camera":0},
                 {"name":"Floor","mesh":0}]})";
    ponko::game("c++ model lights", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        ctx.add_asset_source(ponko::memory_source("stage").with("stage.gltf", stage));
        const ponko::transform3d at = ponko::transform3d_at({10, 0, 0});
        const std::vector<ponko::model_light> lights = ctx.load_lights("stage.gltf");
        CHECK(lights.size() == 2 && std::string(lights[0].name) == "Lantern" && std::string(lights[1].name) == "Sun");
        CHECK(lights[0].kind == PONKO_MODEL_LIGHT_POINT && lights[1].kind == PONKO_MODEL_LIGHT_SUN);
        CHECK(lights[1].sun_intensity == 4 && lights[0].joint == -1);
        const auto lantern = ctx.spawn_light(lights[0], at);
        CHECK(lantern && std::fabs(ctx.world().get<ponko::point_light3d>(*lantern).intensity - 1) < 1e-4f);
        CHECK(std::fabs(ctx.world().get<ponko::transform3d>(*lantern).position.x - 11) < 1e-4f);
        CHECK(!ctx.spawn_light(lights[1], at)); // a sun is the scene's

        const std::vector<ponko::model_camera> shots = ctx.load_cameras("stage.gltf");
        CHECK(shots.size() == 1 && std::string(shots[0].name) == "Shot" && !shots[0].orthographic && shots[0].aspect == 0);
        const ponko::camera3d view = ponko::model_camera_view(shots[0], ctx.camera3d(), at);
        CHECK(view.fov_y == 0.5f && std::fabs(view.position.x - 10) < 1e-4f && std::fabs(view.position.z - 5) < 1e-4f);
        CHECK(ctx.load_cameras("levels/courtyard.gltf").empty() && ctx.load_lights("levels/courtyard.gltf").size() == 1);
        throws_kind([&] { (void)ctx.load_lights("nowhere.gltf"); }, PONKO_ERROR_NOT_FOUND);
    });
}

// Automatic quality leaves alone what the game chose, and headless runs never tune.
static void quality_autotune() {
    ponko::game("c++ quality autotune", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        CHECK(!ctx.quality_autotune_status()); // off by default
        ponko::quality_autotune policy = ponko::quality_autotune_default();
        policy.min_render_scale = 0.6f;
        ctx.set_quality_autotune(policy);
        ctx.pin_shadow_resolution(1024);
        ctx.freeze_quality_autotune();
        const auto status = ctx.quality_autotune_status();
        CHECK(status && status->frozen && status->shadow_resolution_pinned && !status->render_scale_pinned);
        CHECK(status->shadow_resolution == 1024 && status->policy.min_render_scale == 0.6f && status->changes == 0);
        ctx.pin_render_scale(0.75f);
        CHECK(ctx.quality_autotune_status()->render_scale_pinned && ctx.graphics_quality().render_scale == 0.75f);
        throws_kind([&] { ctx.pin_render_scale(9); }, PONKO_ERROR_INVALID);
        throws_kind([&] { ctx.pin_shadow_resolution(1); }, PONKO_ERROR_INVALID);
        policy.target_gpu_ms = 0;
        throws_kind([&] { ctx.set_quality_autotune(policy); }, PONKO_ERROR_INVALID);
        ctx.clear_quality_autotune();
        CHECK(!ctx.quality_autotune_status());
    });
}

// The newest fields of the sun, the picture and a material reach the engine and come back.
static void newest_look_fields() {
    ponko::game("c++ newest look fields", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ponko::post_ex post = ctx.post_ex();
        CHECK(post.motion_blur == 0 && post.film_grain == 0);
        post.motion_blur = 0.5f;
        post.film_grain = 0.25f;
        post.film_grain_response = 0.75f;
        ctx.set_post(post);
        CHECK(ctx.post_ex().motion_blur == 0.5f && ctx.post_ex().film_grain == 0.25f && ctx.post_ex().film_grain_response == 0.75f);

        ponko::lighting_ex light = ctx.lighting_ex();
        CHECK(light.shadow_splits[0] == 0 && !light.shadow_lag);
        light.shadow_splits[0] = 0.1f;
        light.shadow_splits[1] = 0.3f;
        light.shadow_splits[2] = 0.6f;
        light.shadow_lag = true;
        ctx.set_lighting(light);
        CHECK(ctx.lighting_ex().shadow_splits[1] == 0.3f && ctx.lighting_ex().shadow_lag);

        ponko::sky sky = ctx.sky();
        CHECK(sky.fog_distance_glow == 1 && sky.fog_sun_tint.g == 1 && sky.fog_away_tint.g == 1);
        sky.fog_distance_glow = 0.8f;
        sky.fog_sun_tint = ponko::rgb(1, 0.5f, 0.25f);
        ctx.set_sky(sky);
        CHECK(ctx.sky().fog_distance_glow == 0.8f && ctx.sky().fog_sun_tint.g == 0.5f);
    });
}

// One text with a colored name, a picture and two links; a click on a link says which.
static void rich_text() {
    ponko::game("c++ rich text", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        u::tree ui = ctx.ui_retained();
        const std::uint8_t dot[4] = {255, 255, 255, 255};
        ui.set_inline_image("coin", ctx.create_texture(1, 1, dot, sizeof dot));
        ui.set_inline_font("shout", ponko::font{});
        const u::id root = ui.add_panel(u::none, u::layout().column().size(u::percent(1), u::percent(1)).align_items(u::align::start));
        const u::id text = ui.add_label(root, "See [link=rules]the rules[/link] or [link=map]the map[/link].");
        ui.set_rich(text);
        ui.set_italic(text);
        ui.push_modeless(root);
        ui.layout_for({640, 200});
        CHECK(ui.link(text, 0) == "rules" && ui.link(text, 1) == "map");
        std::size_t length = 0;
        CHECK(ponko_ctx_ui_link(ctx.raw(), PONKO_UI_SCREEN, text, 0, nullptr, 0, &length) == PONKO_OK && length == 5);
        throws_kind([&] { (void)ui.link(text, 2); }, PONKO_ERROR_NOT_FOUND);

        const ponko::rect box = ui.rect(text);
        auto click = [&](float x) {
            auto input = u::default_input();
            input.pointer = {x, (box.min.y + box.max.y) / 2};
            input.pressed = input.held = true;
            ui.frame({640, 200}, input);
            input.pressed = input.held = false;
            input.released = true;
            ui.frame({640, 200}, input);
            return ui.events();
        };
        CHECK(click(box.min.x + 3).empty()); // "See " is no link
        const auto events = click(box.max.x - 12);
        CHECK(events.size() == 1 && events[0].kind == u::event_kind::link_clicked && events[0].node == text && events[0].index == 1);
        ui.set_rich(text, false);
        throws_kind([&] { (void)ui.link(text, 0); }, PONKO_ERROR_NOT_FOUND); // plain text again
        throws_kind([&] { ui.set_inline_image("gone", ponko::texture{}); }, PONKO_ERROR_INVALID);
    });
}

// Nodes pinned to places of their parent, the room that is left, and limits.
static void pinned_layouts() {
    ponko::game("c++ pins", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        u::tree ui = ctx.ui_retained();
        const u::id hud = ui.add_panel(u::none, u::layout().column().size(u::percent(1), u::percent(1)).padding(16).max_width(700));
        const u::id clock = ui.add_panel(hud, u::layout().size(80, 30).pin(u::pin::top_right).offset(-4, 2));
        const u::id bar = ui.add_panel(hud, u::layout().row().height(u::points(40)).fill_width().shrink(0));
        ui.add_panel(bar, u::layout().size(100, 40).shrink(0));
        const u::id rest = ui.add_panel(bar, u::layout().height(u::points(40)).fill_width().min_width(20));
        const u::id body = ui.add_panel(hud, u::layout().fill_height().fill_width().max_height(300));
        ui.push_modal(hud);
        ui.layout_for({800, 600});
        CHECK(ui.rect(hud).max.x - ui.rect(hud).min.x == 700);
        CHECK(ui.rect(clock).max.x == ui.rect(hud).max.x - 20 && ui.rect(clock).min.y == 18);
        CHECK(ui.rect(bar).min.y == 16); // the clock takes no room
        CHECK(ui.rect(rest).max.x - ui.rect(rest).min.x == 700 - 32 - 100);
        CHECK(ui.rect(body).max.y - ui.rect(body).min.y == 300);

        PonkoUiLayout bad = u::layout().raw();
        bad.pin = 10;
        CHECK(ponko_ctx_ui_set_layout(ctx.raw(), PONKO_UI_SCREEN, clock, &bad) == PONKO_INVALID_ARGUMENT);
        CHECK(ui.rect(clock).min.y == 18);

        ui.set_device(u::device::controller);
        CHECK(ui.device() == u::device::controller);
        std::uint32_t device = 0;
        CHECK(ponko_ctx_ui_device(ctx.raw(), PONKO_UI_SCREEN, &device) == PONKO_OK && device == PONKO_UI_DEVICE_CONTROLLER);
        CHECK(ponko_ctx_ui_set_device(ctx.raw(), PONKO_UI_SCREEN, 4) == PONKO_INVALID_ARGUMENT);
        ui.set_device(u::device::in_use);
    });
}

// The quests of a day: a list in the row of another list.
static void lists_in_rows() {
    const auto dir = std::filesystem::temp_directory_path() / "ponko-cpp-lists-in-rows";
    std::filesystem::create_directories(dir);
    std::ofstream(dir / "quest.json") << R"({ "format": "ponko-ui", "version": 1, "root": { "kind": "row", "layout": { "height": 30 }, "children": [
        { "kind": "label", "name": "title", "text": "{title}" },
        { "kind": "button", "name": "claim", "text": "Claim", "action": "claim" } ] } })";
    std::ofstream(dir / "day.json") << R"({ "format": "ponko-ui", "version": 1, "root": { "kind": "column", "layout": { "height": 150 }, "children": [
        { "kind": "label", "name": "day", "text": "{day}" },
        { "kind": "list", "name": "quests", "row": "./quest.json", "layout": { "height": 100 } } ] } })";
    std::ofstream(dir / "log.json") << R"({ "format": "ponko-ui", "version": 1, "root": { "kind": "column", "children": [
        { "kind": "list", "name": "days", "row": "./day.json", "layout": { "height": 320 } } ] } })";
    ponko::game("c++ lists in rows", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        struct day { std::string name; std::vector<std::string> quests; };
        const std::vector<day> days{{"Monday", {"Fish", "Sweep"}}, {"Sunday", {}}, {"Friday", {"Rest"}}};
        u::tree ui = ctx.ui_retained();
        const u::id log = ui.open((dir / "log.json").string());
        ui.fill(log, "days", days, [](const day& d, u::list_row& row) {
            row.key(d.name[0]).set("day", d.name);
            row.fill("quests", d.quests, [](const std::string& quest, u::list_row& r) { r.set("title", quest); });
        });
        const auto frame = [&](bool confirm, float down) {
            auto input = u::default_input();
            input.confirm = confirm;
            input.direction = {0, down};
            ui.frame({800, 600}, input);
        };
        for (int i = 0; i < 2; ++i) frame(false, 0);
        CHECK(ui.access_text().find("Sweep") != std::string::npos);
        std::vector<std::vector<std::size_t>> visited;
        for (int i = 0; i < 6; ++i) {
            frame(true, 0);
            auto rows = ui.action_rows(log, "days/quests/claim");
            if (!rows.empty() && (visited.empty() || visited.back() != rows)) visited.push_back(rows);
            frame(false, 0);
            frame(false, 1);
            frame(false, 0);
        }
        CHECK((visited == std::vector<std::vector<std::size_t>>{{0, 0}, {0, 1}, {2, 0}}));
        CHECK(ui.action_rows(log, "days/quests/claim").empty());

        // A cell with no rows changes nothing.
        PonkoUiCell cell{};
        cell.kind = PONKO_UI_CELL_ROWS;
        const char* column = "quests";
        CHECK(ponko_ctx_ui_fill(ctx.raw(), PONKO_UI_SCREEN, log, "days", &column, 1, &cell, nullptr, 1) == PONKO_INVALID_ARGUMENT);
    });
    std::filesystem::remove_all(dir);
}

// "Press Space to jump": the button of an action in a text.
static void actions_in_rich_text() {
    ponko::ui::id hint = 0;
    std::string said;
    ponko::game("c++ action hints", 640, 480)
        .headless_frames(true)
        .sim_system([&](ponko::ctx& ctx) { said = ctx.ui_retained().accessible_name(hint); }, "read")
        .run_headless(4, [&](ponko::ctx& ctx) {
            ponko::action_map map;
            map.set("jump", ponko::action::button({ponko::action_binding::key(PONKO_KEY_SPACE)}));
            ctx.set_actions(map);
            ponko::ui::tree ui = ctx.ui_retained();
            const auto root = ui.add_panel(ponko::ui::none);
            hint = ui.add_label(root, "Press [action=jump] to jump");
            ui.set_rich(hint);
            ui.push_modeless(root);
        });
    CHECK(said == "Press Space to jump");
}

// A terrain file (assets/terrain/bump.json) spawned as a tile with its corner where asked.
static void terrain_files() {
    ponko::game("c++ terrain files", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        const ponko::entity hill = ponko::spawn_terrain_from_file(ctx, "terrain/bump.json", {-4, 0, -4});
        auto world = ctx.world();
        CHECK(world.get<ponko::transform3d>(hill).position.z == -4.0f);
        throws_kind([&] { (void)ponko::spawn_terrain_from_file(ctx, "terrain/nowhere.json", {0, 0, 0}); },
                    PONKO_ERROR_NOT_FOUND);
    });
}

// The bindings of 0.2 that were Rust-only (#387): action read-back and set_action, built-ins and their
// declarations, LOD hysteresis and instance levels, scene compute passes and target effects, keyed audio
// curves, save slots, the immediate UI's font, border and scale, and the ECS diagnostics.
static void remaining_bindings() {
    // An action map reads back by name.
    ponko::action_map map;
    map.set("jump", ponko::action::button({ponko::action_binding::key(PONKO_KEY_SPACE), ponko::action_binding::mouse(PONKO_MOUSE_LEFT)}));
    map.set("move", ponko::action::axis2({ponko::action_binding::keys2(PONKO_KEY_A, PONKO_KEY_D, PONKO_KEY_W, PONKO_KEY_S)}));
    CHECK(map.size() == 2);
    CHECK((map.names() == std::vector<std::string>{"jump", "move"}));
    auto jump = map.get("jump");
    CHECK(jump && jump->kind == 0 && jump->bindings.size() == 2 && jump->bindings[0].first == static_cast<std::uint32_t>(PONKO_KEY_SPACE));
    CHECK(map.get("move")->bindings[0].fourth == static_cast<std::uint32_t>(PONKO_KEY_S));
    CHECK(!map.get("fire"));

    // Built-ins: their declarations, and adding one back where you want it.
    auto navmesh = ponko::access::builtin(ponko::systems::step_navmesh3d);
    CHECK(navmesh.conflicts_before(ponko::access(), false) == 0);
    ponko::access copy = navmesh;
    CHECK(copy.conflicts_before(navmesh, false) == navmesh.conflicts_before(navmesh, false) && copy.conflicts_before(navmesh, false) > 0);
    CHECK(ponko::access::builtin(ponko::systems::draw_sprites).conflicts_before(ponko::access(), false) > 0);
    throws_invalid([] { ponko::access::builtin(ponko::system_id{999}); }, "PONKO_SYSTEM_");
    auto g = ponko::game("bindings", 1, 1);
    g.remove(ponko::systems::draw_tilemaps).add_builtin(ponko::phase::late, ponko::systems::draw_tilemaps);
    const std::string plan = g.schedule_plan();
    CHECK(plan.find("Late\n  ponko::tilemap::draw_tilemaps") != std::string::npos);
    throws_invalid([&] { g.add_builtin(ponko::phase::late, ponko::system_id{999}); }, "PONKO_SYSTEM_");

    // LOD levels for an instance batch.
    const auto near = ponko::lod_renderer_of(ponko::mesh{4});
    const auto far = ponko::lod_renderer_of(ponko::mesh{5});
    const float fov = 1.0f;
    auto levels = ponko::lod_instance_levels(2.0f, {{0.2f, 0, {near}, false, {}}, {0.05f, 0, {far}, false, {}}}, 1.0f, fov, {1.0f, true});
    CHECK(levels && levels->size() == 2 && (*levels)[0].mesh.id == 4);
    CHECK((*levels)[0].max_distance == ponko::lod_distance_at(2.0f, 0.2f, fov));
    auto tinted = near; tinted.color.g = 0.5f;
    CHECK(!ponko::lod_instance_levels(2.0f, {{0.2f, 0, {tinted}, false, {}}}, 1.0f, fov, {1.0f, true}));

    int diagnosed = 0;
    g.add(ponko::phase::after_physics, [&](ponko::ctx& ctx) {
        const std::string json = ctx.ecs_diagnostics();
        diagnosed += json.find("\"entities\":1") != std::string::npos && json.find("\"name\":\"diagnose\"") != std::string::npos;
    }, "diagnose");
    const auto dir = std::filesystem::temp_directory_path() / "ponko-cpp-remaining-bindings";
    std::filesystem::remove_all(dir);
    g.data_dir(dir.string().c_str());
    g.run_headless(1, [](ponko::ctx& ctx) {
        // set_action: one action changes, its id stays, the others stay.
        ctx.set_actions(jump_map());
        const auto id = ctx.action_id("jump");
        ctx.set_action("jump", ponko::action::button({ponko::action_binding::key(PONKO_KEY_J)}));
        CHECK(ctx.action_id("jump") == id);
        CHECK(ctx.actions().get("jump")->bindings[0].first == static_cast<std::uint32_t>(PONKO_KEY_J));
        throws_invalid([&] { ctx.set_action("jump", ponko::action{0, {ponko::action_binding::keys(PONKO_KEY_A, PONKO_KEY_D).raw}}); }, "match");

        // LOD hysteresis.
        auto e = ctx.world().spawn(Pos{0, 0});
        CHECK(ctx.lod_hysteresis(e) == 0.0f);
        ctx.set_lod_hysteresis(e, 0.1f);
        CHECK(ctx.lod_hysteresis(e) == 0.1f);
        throws_invalid([&] { ctx.set_lod_hysteresis(e, 2.0f); }, "between 0 and 1");
        // LOD fade time.
        CHECK(ctx.lod_fade_time(e) == 0.0f);
        ctx.set_lod_fade_time(e, 0.5f);
        CHECK(ctx.lod_fade_time(e) == 0.5f);
        throws_invalid([&] { ctx.set_lod_fade_time(e, -1.0f); }, "0 or more seconds");
        ctx.set_lod_fade_time(e, 0.0f);
        CHECK(ctx.lod_fade_time(e) == 0.0f);

        // Scene compute passes and target effects.
        auto light = ctx.create_render_target(16, 9);
        auto meter = ctx.create_compute("meter", "fn compute(c: Cell) -> vec4<f32> { return vec4<f32>(scene_color(c.uv * frame.screen.xy), 1.0); }");
        ctx.set_scene_compute_passes({ponko::compute_pass_of(meter, light)});
        CHECK(ctx.scene_compute_passes().size() == 1 && ctx.compute_passes().empty());
        auto far_effect = ctx.create_effect("far", "fn effect(p: Pixel) -> vec3<f32> { return vec3<f32>(p.distance); }");
        auto mask = ctx.create_render_target(32, 32);
        ctx.set_target_effects({ponko::target_effect_of(far_effect, mask)});
        auto effects = ctx.target_effects();
        CHECK(effects.size() == 1 && effects[0].target.id == mask.id && !effects[0].has_material);
        CHECK(ctx.effects().empty());

        // Keyed distance curves and the audio lock.
        std::vector<float> samples(800, 0.1f);
        auto beep = ctx.create_sound(8000, samples.data(), samples.size());
        const std::vector<ponko::audio_key> curve{{0.0f, 1.0f}, {0.5f, 0.3f}, {1.0f, 0.0f}};
        ctx.play_sound_at(beep, {3, 0, 0}, ponko::audio_settings3d_defaults(), curve);
        auto speaker = ctx.world().spawn(ponko::transform3d_at({3, 0, 0}));
        ctx.set_audio_source3d(speaker, beep, ponko::audio_settings3d_defaults(), curve);
        throws_invalid([&] { ctx.play_sound_at(beep, {0, 0, 0}, ponko::audio_settings3d_defaults(), {{0.5f, 1.0f}, {0.0f, 0.0f}}); }, "sorted");
        CHECK(ctx.audio_unlocked());

        // Save slots.
        ctx.save_world("b");
        ctx.save_world("a");
        CHECK((ctx.storage_world_slots() == std::vector<std::string>{"a", "b"}));
        ctx.delete_world("a");
        CHECK((ctx.storage_world_slots() == std::vector<std::string>{"b"}));
        // What a load menu shows.
        ctx.set_save_note("Autosave");
        ctx.save_world("auto");
        ctx.save_slot("mine", "Forest, level 7", true);
        const auto slots = ctx.save_slots();
        CHECK(slots.size() == 3 && ctx.latest_save_slot().has_value());
        for (const auto& slot : slots) {
            CHECK(slot.loads() && slot.saved_at_ms.has_value() && slot.seconds_ago.has_value());
            CHECK(slot.text == (slot.name == "mine" ? "Forest, level 7" : slot.name == "auto" ? "Autosave" : ""));
            CHECK(!slot.picture(ctx)); // a run without a screen draws none
        }
        ctx.set_save_note("");
        ctx.delete_world("mine");
        ctx.delete_world("auto");
        CHECK(ctx.storage_is_persistent() && !ctx.storage_is_saving());
        CHECK(ctx.storage_is_available());

        // The immediate widgets.
        CHECK(ctx.ui_immediate_font().id == 0);
        ctx.set_ui_immediate_font(ponko::font{});
        ctx.set_ui_immediate_border_width(2.0f);
        CHECK(ctx.ui_immediate_border_width() == 2.0f);
        ctx.ui_retained().set_scale(2.0f);
        CHECK(ctx.ui_immediate_scale() == 2.0f);
        ctx.world().despawn(speaker);
    });
    CHECK(diagnosed == 1);
    std::filesystem::remove_all(dir);
}

// A menu that opens on Play, a HUD that Escape leaves up, and a glTF floor
// made solid in one call.
static void focus_huds_and_collision_files() {
    const auto file = std::filesystem::temp_directory_path() / "ponko-cpp-solid-floor.gltf";
    std::ofstream(file) << R"({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": 60, "uri": "data:application/octet-stream;base64,AAAAwAAAAAAAAABAAAAAQAAAAAAAAABAAAAAQAAAAAAAAADAAAAAwAAAAAAAAADAAAABAAIAAAACAAMA"}],
        "bufferViews": [{"buffer": 0, "byteLength": 48}, {"buffer": 0, "byteOffset": 48, "byteLength": 12}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-2, 0, -2], "max": [2, 0, 2]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"}]})";
    const std::string path = file.string();
    ponko::game("focus and huds", 1, 1).physics3d({0, -9.81f, 0}).run_headless(0, [&](ponko::ctx& ctx) {
        auto ui = ctx.ui_retained();
        const ponko::vec2 window{800, 600};
        namespace u = ponko::ui;
        auto hud = ui.add_panel(u::none, u::layout().size(300, 40));
        auto count = ui.add_label(hud, "0 / 5", u::layout().size(120, 30));
        ui.show_hud(hud);
        CHECK(ui.is_hud(hud) && ui.is_shown(count) && !ui.wants_keyboard());
        throws([&] { ui.push_screen(hud); });

        auto menu = ui.add_panel(u::none, u::layout().column().size(300, 200));
        auto quit = ui.add_button(menu, "Quit", u::layout().size(120, 40).shrink(0));
        auto play = ui.add_button(menu, "Play", u::layout().size(120, 40).shrink(0));
        ui.set_initial_focus(play);
        ui.push_modal(menu);
        CHECK(ui.focus() == play);
        auto enter = u::default_input();
        enter.confirm = true;
        ui.frame(window, enter);
        auto events = ui.events();
        CHECK(events.size() == 1 && events[0].kind == u::event_kind::clicked && events[0].node == play);
        ui.set_focus(quit);
        CHECK(ui.focus() == quit);
        throws([&] { ui.set_focus(count); });
        ui.clear_focus();
        CHECK(!ui.focus());

        auto escape = u::default_input();
        escape.cancel = true;
        ui.frame(window, escape);
        CHECK(!ui.is_shown(play) && ui.is_shown(count));
        ui.hide_hud(hud);
        CHECK(!ui.is_hud(hud) && !ui.is_shown(count));

        auto floor = ctx.load_collision_mesh(path.c_str());
        CHECK(ctx.load_collision_mesh(path.c_str()).id == floor.id);
        CHECK(ctx.load_collision_mesh(path.c_str(), {2, 1, 2}).id != floor.id);
        throws([&] { ctx.load_collision_mesh(path.c_str(), {1, 1, 1}, true); });
        throws([&] { ctx.load_collision_mesh("no/such.glb"); });
        // The try_ form says why instead of throwing, and finds the same mesh.
        auto again = ctx.try_load_collision_mesh(path.c_str());
        CHECK(again.ok() && again->id == floor.id);
        auto missing = ctx.try_load_collision_mesh("no/such.glb");
        CHECK(!missing && missing.kind() == PONKO_ERROR_NOT_FOUND);
    });
    std::filesystem::remove(file);
}

// The window's safe area: a scenario step feeds a phone's insets, a HUD root made
// inside it is laid out in it, and the context's calls feed and read it by hand.
// gl#202: brain rows signalled with a value, ai::each as the typed loop, a water body's waiting ripples and a
// UI's own safe area.
static void brain_values_ripples_and_ui_area() {
    namespace ai = ponko::ai;
    struct Spot { float x, y; };
    const auto shout = ai::key("shout"), heard = ai::key("heard"), react = ai::key("react");
    std::vector<ponko::entity> listeners;
    int visited = 0, typed = 0, readonly = 0;
    ponko::game("brain values", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 1) {                // on all cores, each row where it is visited
                ctx.world().each_par([&](ponko::entity e, const Spot&, ai::brain_row brain) {
                    const auto at = std::find(listeners.begin(), listeners.end(), e) - listeners.begin();
                    switch (at) {
                    case 0: brain.signal_num(shout, 7.5f); break;
                    case 1: brain.signal_entity(shout, 42); break;
                    case 2: brain.signal_vec2(shout, {1, -2}); break;
                    case 3: brain.signal_vec3(shout, {3, 4, 5}); break;
                    default: brain.signal(shout); break;   // nothing to store
                    }
                });
            }
        }, "shout")
        .sim_system(ai::think, "think")
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 2) return;
            ctx.world().each([&](ponko::entity e, ai::brain_row brain, ai::blackboard_row board, const Spot&) {
                ++visited;
                const auto at = std::find(listeners.begin(), listeners.end(), e) - listeners.begin();
                CHECK(brain.doing(react));
                CHECK(board.num(heard).has_value() == (at == 0));
                CHECK(board.get_entity(heard).has_value() == (at == 1));
                CHECK(board.get_vec2(heard).has_value() == (at == 2));
                CHECK(board.get_vec3(heard).has_value() == (at == 3));
                if (at == 0) CHECK(*board.num(heard) == 7.5f);
                if (at == 1) CHECK(*board.get_entity(heard) == 42);
                if (at == 2) CHECK(board.get_vec2(heard)->x == 1 && board.get_vec2(heard)->y == -2);
                if (at == 3) CHECK(board.get_vec3(heard)->z == 5 && board.get_vec3(heard)->x == 3);
            });
            // ai::each is the typed loop under another name: the same rows, mutable or const.
            ai::each<Spot>(ctx, [&](ponko::entity, ai::brain_row, ai::blackboard_row, Spot& spot) { ++typed; spot.x += 1; });
            ai::each<const Spot>(ctx, [&](ponko::entity e, ai::brain_row, ai::blackboard_row, const Spot& spot) {
                ++readonly;
                CHECK(spot.x == 1 && e == listeners[std::size_t(spot.y)]);
            });
        }, "hear")
        .run_headless(3, [&](ponko::ctx& ctx) {
            ai::add_tree(ctx, "listener", ai::behavior_tree(
                R"({"root": {"sequence": [{"wait_for": "shout", "store": "heard"}, {"do": "react"}]}})"));
            for (int i = 0; i < 5; ++i) {
                const ponko::entity e = ctx.world().spawn(Spot{0, float(i)});
                ai::add_brain(ctx, e, "listener", 1000000);
                listeners.push_back(e);
            }
            ctx.world().spawn(Spot{0, 0});   // no brain: never visited
        });
    CHECK(visited == 5 && typed == 5 && readonly == 5);

    // A body falling in starts ripples with its switch on, none with it off.
    auto splashed = [](bool ripples) {
        std::uint64_t started = 0;
        ponko::entity lake = 0;
        ponko::game("c++ splash", 1, 1)
            .physics3d({0, -9.81f, 0})
            .water()
            .sim_system([&](ponko::ctx& ctx) { started = ctx.water_started_contacts(lake); }, "watch")
            .run_headless(100, [&](ponko::ctx& ctx) {
                lake = ctx.spawn_water(ponko::water_desc::lake({0, 0}, {20, 20}, 0));
                auto box = ponko::box_collider({0.8f, 0.8f, 0.8f});
                box.density = 500;
                const auto body = ctx.world().spawn(ponko::transform3d_at({1, 1.5f, 0}), ponko::dynamic_body3d(), box);
                auto floats = ponko::buoyancy_desc::box({0.8f, 0.8f, 0.8f});
                floats.ripples = ripples;
                ctx.set_buoyancy(body, floats);
                CHECK(ctx.water_waiting_contacts(lake) == 0);
                throws([&] { ctx.water_waiting_contacts(body); });   // a body is no water
                throws([&] { ctx.water_started_contacts(body); });
            });
        return started;
    };
    CHECK(splashed(true) > 0);
    CHECK(splashed(false) == 0);   // a body with the switch off starts none
    ponko::game("c++ touch", 1, 1).water().run_headless(0, [](ponko::ctx& ctx) {
        const auto lake = ctx.spawn_water(ponko::water_desc::lake({0, 0}, {20, 20}, 0));
        ctx.water_touch(lake, {0, 0}, 0.5f, 0.1f);
        ctx.water_touch(lake, {500, 0}, 0.5f, 0.1f);   // outside the ripple area: dropped
        CHECK(ctx.water_waiting_contacts(lake) == 1 && ctx.water_started_contacts(lake) == 1);
    });

    // A name pinned over an entity goes with it.
    {
        ponko::entity hero{};
        ponko::ui::id name = ponko::ui::none;
        ponko::game("c++ pins", 1, 1).run_headless(0, [&](ponko::ctx& ctx) {
            hero = ctx.world().spawn(ponko::transform_at({10, 10}));
            auto ui = ctx.ui_retained();
            CHECK(ui.world_layer() == ui.world_layer());
            name = ui.add_label(ui.world_layer(), "Mia");
            ui.pin_to(name, hero, ponko::vec2{0, -24});
            auto pin = ponko::ui::over(hero, {0, 2, 0});
            pin.at_edges = 12;
            pin.behind_walls = PONKO_UI_BEHIND_WALLS_HIDE;
            ui.pin_to(name, pin);
            pin.behind_walls = 9;
            throws([&] { ui.pin_to(name, pin); });
            throws([&] { ui.pin_to(ponko::ui::none, ponko::ui::over(hero, {0, 2, 0})); });
        });
    }

    // A panel's own safe area.
    ponko::game("c++ panel area", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        const auto e = ctx.world().spawn(ponko::transform3d_at({0, 0, -3}));
        ctx.create_ui_panel(e, 200, 100, {2, 1});
        auto ui = ctx.panel_ui(e);
        auto inside = ui.add_panel(u::none, u::fill());
        auto outside = ui.add_panel(u::none, u::fill());
        ui.set_inside_safe_area(inside);
        ui.show_hud(inside);
        ui.show_hud(outside);
        CHECK(!ui.safe_area());
        const ponko::rect area{{10, 5}, {190, 95}};
        ui.set_safe_area(area);
        CHECK(ui.safe_area() && ui.safe_area()->min.x == 10 && ui.safe_area()->max.y == 95);
        ui.layout_for({200, 100});
        CHECK(ui.rect(inside).min.x == 10 && ui.rect(inside).max.x == 190 && ui.rect(inside).max.y == 95);
        CHECK(ui.rect(outside).min.x == 0 && ui.rect(outside).max.x == 200);
        CHECK(!ctx.ui_retained().safe_area());   // the screen's UI is its own
        ui.clear_safe_area();
        CHECK(!ui.safe_area());
        ui.layout_for({200, 100});
        CHECK(ui.rect(inside).min.x == 0 && ui.rect(inside).max.x == 200);
        throws([&] { ctx.panel_ui(9999).safe_area(); });
    });
}

static void safe_area() {
    struct frame { ponko::rect area, hud, backdrop; };
    std::vector<frame> seen;
    ponko::input_scenario s;
    s.safe_insets(1, {0, 0, 21, 47}).safe_insets(3, {0, 47, 21, 0}).duration(5);
    auto run = ponko::game("c++ notch", 844, 390)
                   .headless_frames(true)
                   .system([&](ponko::ctx& ctx) {
                       auto ui = ctx.ui_retained();
                       seen.push_back({ctx.window_safe_area(), ui.rect(*ui.find("hud")), ui.rect(*ui.find("backdrop"))});
                   })
                   .run_headless_scenario(s, [](ponko::ctx& ctx) {
                       namespace u = ponko::ui;
                       auto ui = ctx.ui_retained();
                       auto backdrop = ui.add_panel(u::none, u::fill());
                       auto hud = ui.add_panel(u::none, u::fill());
                       ui.set_name(backdrop, "backdrop");
                       ui.set_name(hud, "hud");
                       CHECK(!ui.inside_safe_area(hud));
                       ui.set_inside_safe_area(hud);
                       CHECK(ui.inside_safe_area(hud) && !ui.inside_safe_area(backdrop));
                       throws([&] { ui.set_inside_safe_area(9999); });
                       ui.show_hud(backdrop);
                       ui.show_hud(hud);
                   });
    CHECK(run.report.passed());
    auto is = [](ponko::rect r, float x0, float y0, float x1, float y1) {
        return r.min.x == x0 && r.min.y == y0 && r.max.x == x1 && r.max.y == y1;
    };
    CHECK(seen.size() == 5);
    CHECK(is(seen[0].area, 0, 0, 844, 390));
    CHECK(is(seen[1].area, 47, 0, 844, 369) && is(seen[2].area, 47, 0, 844, 369));
    CHECK(is(seen[3].area, 0, 0, 797, 369) && is(seen[4].area, 0, 0, 797, 369));
    for (const auto& f : seen) {
        CHECK(is(f.hud, f.area.min.x, f.area.min.y, f.area.max.x, f.area.max.y));
        CHECK(is(f.backdrop, 0, 0, 844, 390));
    }

    ponko::game("c++ notch calls", 844, 390).run_headless(0, [](ponko::ctx& ctx) {
        CHECK(ctx.window_safe_insets().left == 0 && ctx.window_safe_area().max.x == 844);
        ctx.window_feed_safe_insets({-5, 0, 21, 47});
        const auto insets = ctx.window_safe_insets();
        CHECK(insets.top == 0 && insets.bottom == 21 && insets.left == 47);
        const auto area = ctx.window_safe_area();
        CHECK(area.min.x == 47 && area.max.y == 369);
    });

    // A phone's lifecycle, keyboard and audio session (#476).
    ponko::game("c++ phone lifecycle", 844, 390).run_headless(0, [](ponko::ctx& ctx) {
        using kind = ponko::window_event_kind;
        CHECK(!ctx.window_suspended());
        ctx.window_feed_lifecycle(kind::suspended);
        ctx.window_feed_lifecycle(kind::suspended);
        CHECK(ctx.window_suspended());
        ctx.window_feed_lifecycle(kind::low_memory);
        ctx.window_feed_lifecycle(kind::resumed);
        CHECK(!ctx.window_suspended());
        const auto events = ctx.window_events();
        CHECK(events.size() == 3 && events[0].kind == kind::suspended && events[1].kind == kind::low_memory &&
              events[2].kind == kind::resumed);
        bool refused = false;
        try {
            ctx.window_feed_lifecycle(kind::focused);
        } catch (const ponko::error&) {
            refused = true;
        }
        CHECK(refused);
        // A lost GPU: the reason is the event's text.
        ctx.window_feed_lifecycle(kind::gpu_lost);
        CHECK(ctx.window_events().back().kind == kind::gpu_lost && !ctx.window_events().back().path.empty());
        // Back (Android): the app leaves after the frame unless the game cancels it.
        CHECK(!ctx.window_back_requested());
        ctx.window_feed_lifecycle(kind::back_requested);
        CHECK(ctx.window_back_requested());
        ctx.window_cancel_back();
        CHECK(!ctx.window_back_requested());
        CHECK(ctx.window_keyboard_inset() == 0);
        ctx.window_feed_keyboard_inset(301);
        CHECK(ctx.window_keyboard_inset() == 301);
        CHECK(ctx.audio_session_category() == ponko::audio_session_category::solo_ambient);
        ctx.set_audio_session_category(ponko::audio_session_category::ambient);
        CHECK(ctx.audio_session_category() == ponko::audio_session_category::ambient);
    });
}

// IME composition (#410): a Japanese composition replayed into a text
// input, the context's IME calls, and a composition the focus leaves.
static void ime_composition() {
    using ponko::scenario_check;
    ponko::input_scenario s;
    s.click(0, "chat")
        .ime(1, ponko::ime_enabled())
        .ime(1, ponko::ime_preedit("にほん", 9, 9))
        .ime(2, ponko::ime_preedit("日本", 0, 6))
        .ime(3, ponko::ime_commit("日本"))
        .expect(3, scenario_check::ui("chat").text("日本"))
        .duration(4);
    std::vector<std::string> shown;
    auto run = ponko::game("c++ ime", 640, 480)
                   .headless_frames(true)
                   .system([&](ponko::ctx& ctx) {
                       auto ui = ctx.ui_retained();
                       shown.push_back(ui.preedit(*ui.find("chat")));
                       CHECK(ctx.ime_allowed() && ui.wants_ime() && ui.ime_area());
                   })
                   .run_headless_scenario(s, [](ponko::ctx& ctx) {
                       namespace u = ponko::ui;
                       auto ui = ctx.ui_retained();
                       auto root = ui.add_panel(u::none, u::fill());
                       auto chat = ui.add_text_input(root, "", u::fixed(300, 30));
                       ui.set_name(chat, "chat");
                       CHECK(ui.ime_allowed(chat));
                       ui.push_screen(root);
                   });
    CHECK(run.report.passed());
    CHECK(shown.size() == 4 && shown[1] == "にほん" && shown[2] == "日本" && shown[3].empty());

    ponko::game("c++ ime calls", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ctx.set_ime_allowed(true);
        ctx.set_ime_cursor_area(ponko::rect{{10, 20}, {11, 38}});
        CHECK(ctx.ime_allowed() && ctx.ime_cursor_area() && ctx.ime_cursor_area()->min.x == 10);
        ctx.feed_ime(ponko::ime_preedit("한", 3, 3));
        CHECK(ctx.preedit() == "한" && ctx.composing());
        CHECK(ctx.preedit_cursor() && ctx.preedit_cursor()->second == 3);
        ctx.cancel_composition();
        CHECK(ctx.preedit().empty() && !ctx.preedit_cursor());
        ctx.feed_ime(ponko::ime_preedit("zhong"));
        ctx.feed_ime(ponko::ime_disabled());
        CHECK(ctx.preedit().empty());

        namespace u = ponko::ui;
        auto ui = ctx.ui_retained();
        auto root = ui.add_panel(u::none, u::fill());
        auto name = ui.add_text_input(root, "", u::fixed(300, 30));
        auto pin = ui.add_text_input(root, "", u::fixed(300, 30));
        ui.set_ime_allowed(pin, false);
        CHECK(!ui.ime_allowed(pin));
        ui.push_screen(root);
        ui.set_focus(name);
        u::composition c{};
        c.preedit = "にほ";
        c.composing = true;
        ui.frame({800, 600}, u::default_input(), c);
        CHECK(ui.preedit(name) == "にほ" && !ui.composition_interrupted());
        ui.set_focus(pin);
        ui.frame({800, 600}, u::default_input(), c);
        CHECK(ui.composition_interrupted() && ui.preedit(name).empty() && !ui.wants_ime());
    });
}

static void touch_input() {
    ponko::game("c++ touch", 960, 540).run_headless(0, [](ponko::ctx& ctx) {
        using ponko::action;
        using ponko::action_binding;
        ctx.set_action("fire", action::button({action_binding::gesture(ponko::gesture::tap)}));
        ctx.set_action("zoom", action::axis({action_binding::gesture_axis(ponko::gesture_axis::pinch)}));
        ctx.set_action("pan", action::axis2({action_binding::drag(2.0f)}));
        ctx.set_action("move", action::axis2({action_binding::keys2(PONKO_KEY_A, PONKO_KEY_D, PONKO_KEY_W, PONKO_KEY_S)}));
        ctx.set_action("jump", action::button({action_binding::key(PONKO_KEY_SPACE)}));

        // A tap presses "fire" and is a gesture event and a press a rebinding screen can bind.
        ctx.feed_touch(1, ponko::touch_phase::started, {100, 80});
        ctx.feed_touch(1, ponko::touch_phase::ended, {101, 80});
        CHECK(ctx.action_pressed("fire"));
        const auto events = ctx.gesture_events();
        CHECK(events.size() == 1 && events[0].gesture == static_cast<std::uint32_t>(ponko::gesture::tap));
        const auto pressed = ctx.pressed_this_frame();
        CHECK(pressed.size() == 1 && pressed[0].is_gesture() && pressed[0].gesture() == ponko::gesture::tap);

        // A finger moving is a drag: listed, its movement on "pan" (scaled by 2).
        ctx.feed_touch(2, ponko::touch_phase::started, {300, 300});
        ctx.feed_touch(2, ponko::touch_phase::moved, {340, 290});
        const auto fingers = ctx.touches();
        CHECK(fingers.size() == 1 && fingers[0].id == 2 && !fingers[0].claimed);
        CHECK(ctx.drag_delta().x == 40 && ctx.pinch_scale() == 1 && ctx.rotation_delta() == 0);
        CHECK(ctx.action_axis2("pan").x == 80);
        ctx.feed_touch(2, ponko::touch_phase::cancelled, {340, 290});

        auto settings = ctx.gesture_settings();
        CHECK(settings.long_press_time == 0.5f);
        settings.long_press_time = 0.8f;
        ctx.set_gesture_settings(settings);
        CHECK(ctx.gesture_settings().long_press_time == 0.8f);

        // On-screen controls: a finger on the button holds "jump"; the stick walks.
        ctx.set_touch_device(true);
        CHECK(ctx.touch_device());
        ctx.set_touch_controls(ponko::touch_controls().stick("move").button("jump", "A").corner_button("pause", "II"));
        const auto stick = ctx.touch_control_center("move");
        const auto jump = ctx.touch_control_center("jump");
        CHECK(stick && jump && stick->x < 480 && jump->x > 480);
        CHECK(!ctx.touch_control_center("nope") && !ctx.set_touch_control_shown("nope", false));
        ctx.feed_touch(3, ponko::touch_phase::started, *jump);
        ctx.feed_touch(4, ponko::touch_phase::started, *stick);
        ctx.feed_touch(4, ponko::touch_phase::moved, {stick->x + 300, stick->y});
        CHECK(ctx.action_down("jump") && ctx.action_axis2("move").x > 0.99f);
        CHECK(ctx.set_touch_control_shown("pause", false));
        // The same by an action id, resolved once.
        const ponko::action_id jump_id = ctx.action_id("jump");
        CHECK(ctx.touch_control_center(jump_id) && ctx.touch_control_center(jump_id)->x == jump->x);
        CHECK(ctx.set_touch_control_shown(jump_id, true) && !ctx.touch_control_center(ponko::action_id::none()));
        ctx.set_touch_controls_show(ponko::touch_show::never);
        ctx.remove_touch_controls();
        CHECK(!ctx.touch_control_center("move"));
    });

    // A scenario's touch step.
    ponko::input_scenario scenario;
    scenario.touch(2, 1, ponko::touch_phase::started, {40, 50});
    CHECK(scenario.to_json().find("\"touch\"") != std::string::npos);
}

static void localization() {
    CHECK(ponko::plural("en", 1) == ponko::plural_category::one);
    CHECK(ponko::plural("ar", 11) == ponko::plural_category::many);
    ponko::game("c++ locale", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        CHECK(!ctx.storage_is_available());   // no app id: the game keeps no files
        bool threw = false;
        try { ctx.load_strings("lang/none.json"); } catch (const ponko::error&) { threw = true; }
        CHECK(threw);
        // The try_ form returns the same error without throwing.
        auto none = ctx.try_load_strings("lang/none.json");
        CHECK(!none && none.kind() == PONKO_ERROR_NOT_FOUND);
        CHECK(std::string(none.error().what()).find("lang/none.json") != std::string::npos);
        auto missing_json = ctx.try_load_json<game::Tuning>("no/such.json");
        CHECK(!missing_json && missing_json.kind() == PONKO_ERROR_NOT_FOUND);
        ctx.insert_strings_json(R"({"language": "en", "name": "English", "strings": {
            "time": "Time {seconds:1} s", "hi": "Hi {name}", "lives": {"one": "{count} life", "other": "{count} lives"}}})");
        ctx.insert_strings_json(R"({"language": "ar", "name": "Arabic", "strings": {"time": "{seconds:1}"}})");
        auto languages = ctx.languages();
        CHECK(languages.size() == 2 && languages[0].code == "en" && languages[1].name == "Arabic");
        CHECK(ctx.language() == "en" && !ctx.language_is_rtl());
        CHECK(ctx.format("time", {ponko::arg("seconds", 2.25)}) == "Time 2.2 s");
        CHECK(ctx.format("hi", {ponko::arg("name", "Ada")}) == "Hi Ada");
        CHECK(ctx.format("lives", {ponko::arg("count", 1LL)}) == "1 life");
        CHECK(ctx.format_number(125.0, 0) == "125" && ctx.format_number(0.25) == "0.25");
        const auto revision = ctx.strings_revision();
        CHECK(ctx.strings_revision() == revision);
        CHECK(!ctx.language_font());
        namespace u = ponko::ui;
        auto ui = ctx.ui_retained();
        auto root = ui.add_panel(u::none, u::fill());
        auto label = ui.add_label(root, "", u::fixed(200, 30));
        ui.set_text_key(label, "lives", {ponko::arg("count", 3)});
        ui.localize();
        CHECK(ui.text(label) == "3 lives");
        CHECK(!ctx.set_language("xx") && ctx.set_language("ar"));
        CHECK(ctx.language_is_rtl() && ctx.strings_revision() != revision);
        ctx.set_language_font("ar", ponko::font{0});
        CHECK(ctx.language_font() && ctx.language_font()->id == 0);
        CHECK(ctx.missing_strings().find("\"hi\" is missing") != std::string::npos);
    });
}

// 2D skeletons through the wrapper: a file in memory (its image from assets/),
// on an entity, driven by clips, the state machine, IK, events and slots.
static void skeletons2d() {
    const std::string rig = R"({ "format": "ponko-skeleton2d", "version": 1,
      "bones": [{ "name": "root" }, { "name": "upper", "parent": "root", "length": 10 },
        { "name": "lower", "parent": "upper", "x": 10, "length": 10 }, { "name": "goal", "parent": "root", "x": 15 }],
      "slots": [{ "name": "body", "bone": "root", "attachment": "body" }],
      "skins": [{ "name": "default", "attachments": [
        { "slot": "body", "name": "body", "image": "crab.png", "size": [8, 8] },
        { "slot": "body", "name": "fist", "image": "crab.png", "size": [4, 4] }] }],
      "ik": [{ "name": "reach", "bones": ["upper", "lower"], "target": "goal", "mix": 0 }],
      "clips": [{ "name": "idle", "duration": 1, "events": [{ "time": 0.5, "name": "blink" }] },
        { "name": "wave", "bones": [{ "bone": "root",
          "translate": [{ "time": 0, "value": [0, 0] }, { "time": 1, "value": [10, 0] }] }] }],
      "graph": { "parameters": [{ "name": "speed", "float": 0 }, { "name": "jump", "trigger": false }],
        "states": [{ "name": "idle", "clip": "idle" }, { "name": "wave", "clip": "wave", "loop": false }],
        "transitions": [{ "from": "idle", "to": "wave", "when": [{ "trigger": "jump" }] }] } })";
    const std::string hidden_slot = R"({ "skeleton": { "spine": "4.2.11" },
      "bones": [{ "name": "root" }], "slots": [{ "name": "hat", "bone": "root", "visible": false }] })";
    ponko::game("skeletons2d", 1, 1).hot_reload(false).run_headless(0, [&](ponko::ctx& ctx) {
        ctx.add_asset_source(ponko::memory_source("skeletons").with("rig.json", rig).with("hidden-slot.json", hidden_slot));
        CHECK(ctx.load_skeleton2d("rig.json").empty());
        auto warnings = ctx.load_skeleton2d("hidden-slot.json");
        CHECK(warnings.size() == 1 && warnings[0].find("hidden-slot.json: Spine hidden slots") == 0);
        throws_kind([&] { ctx.load_skeleton2d("missing.json"); }, PONKO_ERROR_NOT_FOUND);

        ponko::entity e = ctx.world().spawn(ponko::transform_at({0, 0}));
        ctx.set_skeleton2d(e, "rig.json");
        ctx.skeleton2d_set_manual(e, true);
        ctx.skeleton2d_update(e, 0);
        CHECK(ctx.skeleton2d_state(e) == std::optional<std::size_t>(0));

        std::size_t wave = ctx.skeleton2d_state_index(e, "wave");
        std::size_t speed = ctx.skeleton2d_parameter_index(e, "speed");
        std::size_t jump = ctx.skeleton2d_parameter_index(e, "jump");
        ctx.skeleton2d_set_float(e, speed, 2);
        throws_invalid([&] { ctx.skeleton2d_set_float(e, speed, NAN); }, "not finite");
        throws_invalid([&] { ctx.skeleton2d_set_bool(e, speed, true); }, "not a bool parameter");
        throws_invalid([&] { ctx.skeleton2d_crossfade_state(e, 9, 0); }, "no such animation state 9");
        ctx.skeleton2d_set_trigger(e, jump);
        ctx.skeleton2d_update(e, 0.5f);
        CHECK(ctx.skeleton2d_state(e) == std::optional<std::size_t>(wave));
        CHECK(std::fabs(ctx.skeleton2d_normalized_time(e) - 0.5f) < 1e-4f && !ctx.skeleton2d_finished(e));
        CHECK(std::fabs(ctx.skeleton2d_bone_position(e, 0).x - 5) < 1e-4f);
        CHECK(ctx.skeleton2d_normalized_time_f64(e) == 0.5);

        ctx.skeleton2d_play(e, "wave", false);
        ctx.skeleton2d_update(e, 1.5f);
        CHECK(ctx.skeleton2d_finished(e) && !ctx.skeleton2d_state(e));
        ctx.skeleton2d_crossfade(e, "idle", 0);
        ctx.skeleton2d_update(e, 0.6f);
        CHECK(ctx.skeleton2d_next_event(e) == std::optional<std::string>("blink"));
        CHECK(!ctx.skeleton2d_next_event(e));
        throws_kind([&] { ctx.skeleton2d_play(e, "fly"); }, PONKO_ERROR_NOT_FOUND);

        std::size_t reach = ctx.skeleton2d_ik_index(e, "reach");
        std::size_t upper = ctx.skeleton2d_bone_index(e, "upper");
        ctx.skeleton2d_set_ik_target(e, reach, {0, 20});
        ctx.skeleton2d_set_ik_mix(e, reach, 1);
        ctx.skeleton2d_update(e, 0);
        CHECK(std::fabs(ctx.skeleton2d_bone_rotation(e, upper) - 1.5707964f) < 1e-4f);
        ctx.skeleton2d_clear_ik_target(e, reach);

        // One-off posing after the update: look-at, then two-bone IK.
        std::size_t lower = ctx.skeleton2d_bone_index(e, "lower");
        ctx.skeleton2d_set_ik_mix(e, reach, 0);
        ctx.skeleton2d_update(e, 0);
        ctx.skeleton2d_look_at(e, upper, {0, 10});
        CHECK(std::fabs(ctx.skeleton2d_bone_rotation(e, upper) - 1.5707964f) < 1e-4f);
        ctx.skeleton2d_two_bone_ik(e, upper, lower, {10, 10});
        CHECK(std::fabs(ctx.skeleton2d_bone_rotation(e, upper)) < 1e-4f);
        CHECK(std::fabs(ctx.skeleton2d_bone_rotation(e, lower) - 1.5707964f) < 1e-4f);
        CHECK(std::fabs(ctx.skeleton2d_bone_position(e, lower).x - 10) < 1e-4f);
        ctx.skeleton2d_two_bone_ik(e, upper, lower, {10, 10}, false);
        CHECK(std::fabs(ctx.skeleton2d_bone_position(e, lower).y - 10) < 1e-4f);
        throws_invalid([&] { ctx.skeleton2d_two_bone_ik(e, lower, upper, {10, 10}); },
                       "the lower bone must be a child of the upper one");

        std::size_t body = ctx.skeleton2d_slot_index(e, "body");
        ctx.skeleton2d_set_attachment(e, body, "fist");
        ctx.skeleton2d_update(e, 0);
        CHECK(ctx.skeleton2d_attachment(e, body) == "fist");
        ctx.skeleton2d_set_attachment(e, body, nullptr);
        ctx.skeleton2d_update(e, 0);
        CHECK(ctx.skeleton2d_attachment(e, body).empty());
        ctx.skeleton2d_reset_attachment(e, body);
        throws_kind([&] { ctx.skeleton2d_set_skin(e, "gold"); }, PONKO_ERROR_NOT_FOUND);
        ctx.skeleton2d_set_look(e, 1, {1, 1, 1, 1}, 0.5f);
        ctx.skeleton2d_set_physics_movement(e, 0.5f);
        throws_invalid([&] { ctx.skeleton2d_set_physics_movement(e, -1); }, "not negative");
        ctx.skeleton2d_moved(e, ponko::transform2d{}, ponko::transform2d{});
        ctx.skeleton2d_reset_physics(e);
        ctx.remove_skeleton2d(e);
        throws([&] { ctx.skeleton2d_update(e, 0); });
    });
    CHECK(ponko::systems::update_skeletons2d == ponko::system_id{PONKO_SYSTEM_UPDATE_SKELETONS2D});
}

// Versioned descriptors, retargeting and prediction.
struct walker {
    std::int32_t x = 0, vx = 0;
    bool operator==(const walker& o) const { return x == o.x && vx == o.vx; }
};
static void walk(walker& w, const std::int32_t& a) { w.vx += a; w.x += w.vx; }

static void versioned_descriptors_retargeting_and_prediction() {
    // Prediction: a correction replays the newer inputs with the same step.
    ponko::prediction<walker, std::int32_t> client(walker{});
    for (std::int32_t a : {1, 2, 3}) client.predict(a, walk);
    CHECK(client.state() == (walker{10, 6}) && client.next_seq() == 3);
    auto r = client.reconcile(0, walker{11, 1}, walk);
    CHECK(r.corrected() && r.replayed == 2 && r.before && *r.before == (walker{10, 6}));
    CHECK(client.state() == (walker{20, 6}) && client.acked() == std::optional<std::uint16_t>(0));
    auto unacked = client.unacked();
    CHECK(unacked.size() == 2 && unacked[0].first == 1 && unacked[1].second == 3);
    // The same inputs replayed again give the same state (deterministic replay).
    ponko::prediction<walker, std::int32_t> twin(walker{});
    for (std::int32_t a : {1, 2, 3}) twin.predict(a, walk);
    twin.reconcile(0, walker{11, 1}, walk);
    CHECK(twin.state() == client.state() && twin.previous() == client.previous());
    // A step that throws: the exception comes out of the call; reset recovers.
    bool thrown = false;
    try {
        client.predict(7, [](walker&, const std::int32_t&) { throw std::range_error("too fast"); });
    } catch (const std::range_error& e) {
        thrown = std::string(e.what()) == "too fast";
    }
    CHECK(thrown);
    client.reset(walker{1, 0});
    CHECK(client.state() == (walker{1, 0}) && client.unacked().empty());
    CHECK(client.stats().predicted == 4 && client.stats().corrections == 1);
    // The server's side.
    ponko::input_queue<std::int32_t> queue;
    CHECK(queue.push(1, 20) == PONKO_INPUT_ADDED && queue.push(0, 10) == PONKO_INPUT_ADDED);
    CHECK(queue.push(1, 20) == PONKO_INPUT_DUPLICATE && !queue.ack());
    auto first = queue.pop();
    CHECK(first && first->first == 0 && first->second == 10);
    CHECK(queue.pop()->second == 20 && !queue.pop() && queue.ack() == std::optional<std::uint16_t>(1));

    // Query filters and colliders in their versioned forms.
    auto f = ponko::query_filter_ex_of(ponko::filter2d{}.groups(ponko::groups(~0u, 4)).with_sensors());
    CHECK(f.struct_size == sizeof(ponko::query_filter_ex) && f.groups.filter == 4 && f.sensors);
    auto c = ponko::collider_ex_of(ponko::circle_collider(3));
    CHECK(c.collider.radius == 3 && c.groups.memberships == ~0u && c.point_count == 0);
    CHECK(ponko::nav_bake_ex_defaults().settings.agent_height == ponko::nav_bake_defaults().agent_height);
    CHECK(ponko::lighting_ex_defaults().shadow_sun_size_degrees > 0.5f);

    ponko::game("c++ descriptors", 64, 64).physics({0, 0}).run_headless(1, [](ponko::ctx& ctx) {
        // Lighting with the sun's size for contact-hardening shadows.
        auto l = ctx.lighting_ex();
        l.lighting.shadow_filter = 4;
        l.shadow_sun_size_degrees = 2.0f;
        ctx.set_lighting(l);
        CHECK(ctx.lighting_ex().shadow_sun_size_degrees == 2.0f && ctx.lighting().shadow_filter == 4);
        l.shadow_sun_size_degrees = 50.0f;
        throws_kind([&] { ctx.set_lighting(l); }, PONKO_ERROR_INVALID);
        CHECK(ctx.lighting_ex().shadow_sun_size_degrees == 2.0f);
        // The 5x5 and 7x7 tent shadow filters.
        auto tent = ctx.lighting();
        tent.shadow_filter = ponko::shadow_filter_tent7;
        ctx.set_lighting(tent);
        CHECK(ctx.lighting().shadow_filter == ponko::shadow_filter_tent7 && ponko::shadow_filter_tent5 == 5u);
        tent.shadow_filter = ponko::shadow_filter_tent7 + 1;
        throws_kind([&] { ctx.set_lighting(tent); }, PONKO_ERROR_INVALID);
        // A material with a stencil, from one description.
        auto d = ponko::material_desc_ex_of(ponko::material_of(ponko::colors::white));
        d.has_stencil = true;
        d.stencil = ponko::stencil_mark(2);
        auto m = ctx.create_material(d);
        ctx.update_material(m, d);
        // Version 2: a clear coat and a sheen, unlit refused out of range.
        CHECK(!d.unlit && d.layers.ior == 1.5f && d.layers.clearcoat == 0.0f);
        d.has_stencil = false;
        d.layers.clearcoat = 1.0f;
        d.layers.sheen_color = ponko::colors::white;
        ctx.update_material(m, d);
        d.layers.anisotropy = 2.0f;
        throws_kind([&] { ctx.update_material(m, d); }, PONKO_ERROR_INVALID);
        // Version 4: glass with a volume, dispersion, diffuse transmission and scatter; out of range refused.
        d = ponko::material_desc_ex_of(ponko::material_of(ponko::colors::white));
        CHECK(d.transmission.factor == 0.0f && std::isinf(d.transmission.attenuation_distance));
        d.transmission.factor = 1.0f;
        d.transmission.thickness = 0.15f;
        d.transmission.attenuation_distance = 3.0f;
        d.transmission.attenuation_color = {0.7f, 0.9f, 0.8f, 1.0f};
        d.transmission.dispersion = 0.5f;
        d.transmission.diffuse = 0.25f;
        d.transmission.scatter = 0.5f;
        d.transmission.scatter_anisotropy = -0.5f;
        ctx.update_material(m, d);
        const std::uint8_t white_px[4] = {255, 255, 255, 255};
        const auto image = ctx.create_texture(1, 1, white_px, sizeof white_px);
        d.transmission.has_map = true;
        d.transmission.map = image;
        d.transmission.has_diffuse_color_map = true;
        d.transmission.diffuse_color_map = image;
        ctx.update_material(m, d);
        d.transmission.scatter_anisotropy = 2.0f;
        throws_kind([&] { ctx.update_material(m, d); }, PONKO_ERROR_INVALID);
        // Version 5: a separate texture transform for the emissive map.
        d = ponko::material_desc_ex_of(ponko::material_of(ponko::colors::white));
        d.desc.has_emissive_map = true;
        d.desc.emissive_map = image;
        auto& uv = d.texture_transform_overrides;
        uv.transform_mask = 1u << PONKO_TEXTURE_MAP_EMISSIVE;
        uv.transforms[PONKO_TEXTURE_MAP_EMISSIVE].offset[0] = 0.5f;
        ctx.update_material(m, d);
        uv.uv1_mask = 1u << PONKO_TEXTURE_MAP_COUNT;
        throws_kind([&] { ctx.update_material(m, d); }, PONKO_ERROR_INVALID);
        // A material can read both the per-material and the shared inputs.
        d = ponko::material_desc_ex_of(ponko::material_of(ponko::colors::white));
        d.desc.has_shader = true;
        d.desc.shader = ctx.create_shader("extra inputs",
            "// ponko: material inputs\nfn surface(s: Surface) -> Surface { return s; }");
        d.has_custom_inputs = true;
        d.custom_inputs.values[11][0] = 0.75f;
        ctx.update_material(m, d);
        ponko::material_globals globals{};
        globals.values[15][0] = 0.4f;
        ctx.set_material_globals(globals);
        // A collider and its groups in one call.
        auto world = ctx.world();
        auto e = world.spawn(ponko::transform_at({0, 0}), ponko::fixed_body());
        auto wall = ponko::collider_ex_of(ponko::circle_collider(5));
        wall.groups = ponko::groups(2, ~0u);
        world.set(e, wall);
        CHECK(world.collider_groups(e).memberships == 2 && world.get_collider_ex(e).collider.radius == 5);
        // The side it is solid from, alone and with the rest.
        world.set_collider_one_way(e, {0, -1});
        CHECK(world.collider_one_way(e).y == -1 && world.get_collider_ex(e).one_way.y == -1);
        world.set(e, wall);
        CHECK(world.collider_one_way(e).y == 0 && !ctx.drop_through(e));
        // Retargeting between two humanoids, the second half the size.
        const int parents[15] = {-1, 0, 1, 1, 3, 4, 1, 6, 7, 0, 9, 10, 0, 12, 13};
        const float at[15][3] = {{0, 1, 0}, {0, .1f, 0}, {0, .5f, 0}, {.2f, .4f, 0}, {.3f, 0, 0}, {.3f, 0, 0},
            {-.2f, .4f, 0}, {-.3f, 0, 0}, {-.3f, 0, 0}, {.1f, -.05f, 0}, {0, -.45f, 0}, {0, -.45f, 0},
            {-.1f, -.05f, 0}, {0, -.45f, 0}, {0, -.45f, 0}};
        const char* a[15] = {"Hips", "Spine", "Head", "LeftArm", "LeftForeArm", "LeftHand", "RightArm",
            "RightForeArm", "RightHand", "LeftUpLeg", "LeftLeg", "LeftFoot", "RightUpLeg", "RightLeg", "RightFoot"};
        const char* b[15] = {"pelvis", "spine_01", "head", "upperarm_l", "lowerarm_l", "hand_l", "upperarm_r",
            "lowerarm_r", "hand_r", "thigh_l", "calf_l", "foot_l", "thigh_r", "calf_r", "foot_r"};
        auto rig = [&](const char* const* names, float size) {
            std::vector<ponko::joint> joints(15);
            for (int i = 0; i < 15; ++i) {
                joints[i].name = names[i];
                joints[i].parent = parents[i];
                joints[i].rest = ponko_transform3d_at({at[i][0] * size, at[i][1] * size, at[i][2] * size});
            }
            auto s = world.spawn();
            ctx.set_skeleton(s, joints);
            return s;
        };
        auto source = rig(a, 1), target = rig(b, .5f);
        auto source_map = ctx.detect_humanoid_map(source);
        auto target_map = ctx.detect_humanoid_map(target);
        CHECK(target_map.missing().empty() && target_map.get(PONKO_HUMAN_BONE_HIPS) == std::optional<std::uint32_t>(0));
        ponko::humanoid_map empty;
        CHECK(!empty.missing().empty());
        throws_kind([&] { (void)ctx.create_retargeter(source, empty, target, target_map); }, PONKO_ERROR_INVALID);
        auto retarget = ctx.create_retargeter(source, source_map, target, target_map);
        CHECK(std::fabs(retarget.scale() - .5f) < 1e-4f);
        ctx.retarget_pose(retarget, source, target);
        ponko::clip idle("idle");
        ponko::clip idle_b = retarget.retarget(idle);
        CHECK(idle_b.raw() != nullptr);
        CHECK(std::string(ponko::human_bone_name(PONKO_HUMAN_BONE_HEAD)) == "head");
    });
}

// Game states from C++: a pause pushed over play, on-enter and on-exit
// order, changes at the end of the tick that asks, a save and a load, a
// timed state, and a system with a condition.
enum class screen : std::uint32_t { title, playing, paused, fading };

// What belongs to a state goes with it: entities with their children, the
// work given to ctx.on_exit, and an asset group with what no other has.
static void what_belongs_to_a_state() {
    int menus = 0, stopped = 0;
    ponko::game g("belongs", 1, 1);
    g.state(screen::playing)
        .on_enter(screen::playing, [&stopped](ponko::ctx& ctx) {
            auto w = ctx.world();
            const auto level = w.spawn(PonkoTransform2D{});
            w.set_parent(w.spawn(PonkoTransform2D{}), level);
            w.despawn_on_exit(level, screen::playing);
            ctx.on_exit(screen::playing, [&stopped](ponko::ctx&) { stopped++; });
        })
        .on_enter(screen::paused, [](ponko::ctx& ctx) {
            auto w = ctx.world();
            w.despawn_on_exit(w.spawn(PonkoTransform2D{}), screen::paused);
        })
        .sim_system([&](ponko::ctx& ctx) {
            switch (ctx.sim_tick()) {
            case 1: ctx.push_state(screen::paused); break;
            case 2: menus = static_cast<int>(ctx.world().size()); CHECK(stopped == 0); ctx.pop_state(); break;
            case 3: CHECK(ctx.world().size() == 2); ctx.set_state(screen::title); break;
            case 4: CHECK(ctx.world().size() == 0 && stopped == 1); break;
            default: break;
            }
        });
    g.run_headless(5);
    CHECK(menus == 3);
    ponko::game groups("groups", 1, 1);
    groups.setup([](ponko::ctx& ctx) {
        const auto id = ctx.start_asset_group(ponko::asset_group("cave"));
        ctx.free_asset_group(id);
        CHECK(ctx.asset_group_state(id) == ponko::group_state::freed && ctx.find_asset_group("cave") == 0);
    });
    groups.run_headless(1);
}

static void game_states() {
    struct entry {
        char what;
        screen s;
        std::uint64_t tick;
        bool operator==(const entry& o) const { return what == o.what && s == o.s && tick == o.tick; }
    };
    std::vector<entry> log;
    std::vector<screen> seen;
    int played = 0, drawn = 0, even = 0, checked = 0;
    // Ticks run so far: the load puts sim_tick back to the save's.
    std::uint64_t rewound = 0;
    auto tick = [&rewound](ponko::ctx& ctx) { return ctx.sim_tick() + rewound; };
    const auto dir = std::filesystem::temp_directory_path() / "ponko-cpp-states";
    std::filesystem::remove_all(dir);

    ponko::game g("states", 1, 1);
    g.data_dir(dir.string().c_str()).fixed_hz(10).state(screen::title);
    for (screen s : {screen::title, screen::playing, screen::paused, screen::fading}) {
        g.on_enter(s, [&log, tick](ponko::ctx& ctx) { log.push_back({'e', ctx.state<screen>(), tick(ctx)}); });
        g.on_exit(s, [&log, tick](ponko::ctx& ctx) { log.push_back({'x', ctx.state<screen>(), tick(ctx)}); });
    }
    g.sim_system([&rewound, tick](ponko::ctx& ctx) {
        switch (tick(ctx)) {
        case 1:
            ctx.set_state(screen::playing);
            CHECK(ctx.state<screen>() == screen::title);  // applies at the end of the tick
            break;
        case 4: ctx.push_state(screen::paused); break;
        case 6:
            CHECK(ctx.in_state_stack(screen::playing) && ctx.state_ticks() == 2);
            ctx.save_world("states");
            break;
        case 7: ctx.pop_state(); break;
        case 9: ctx.set_state(screen::title); break;
        case 11:
            ctx.load_world("states");  // the pause over play, at once, with no work run
            CHECK(ctx.sim_tick() == 6);  // the clock goes on from the save
            rewound = 11 - 6;
            CHECK(ctx.state<screen>() == screen::paused && ctx.in_state_stack(screen::playing));
            ctx.delete_world("states");
            break;
        case 12: ctx.pop_state(); break;
        case 13:
            CHECK(ctx.state_ticks() == 4);  // play's count goes on after the pause
            ctx.set_state(screen::fading);
            break;
        default: break;
        }
    }, "menus");
    // A timed state: three ticks (0.3 s at 10 Hz), then the title.
    g.add_in_state(ponko::phase::sim_last, screen::fading, [](ponko::ctx& ctx) {
        if (ctx.state_ticks() * 0.1 >= 0.3 - 1e-6) ctx.set_state(screen::title);
    }, "fade");
    g.add_in_state(ponko::phase::sim_last, screen::playing, [&played](ponko::ctx&) { played++; }, "play");
    g.add_in_stack(ponko::phase::sim_last, screen::playing, [&drawn](ponko::ctx&) { drawn++; }, "draw");
    g.add(ponko::phase::sim_last, [&seen](ponko::ctx& ctx) { seen.push_back(ctx.state<screen>()); }, "watch");
    g.add_if(ponko::phase::sim_last,
             [&checked, tick](ponko::ctx& ctx) { checked++; return tick(ctx) % 2 == 0; },
             [&even](ponko::ctx&) { even++; }, "even");
    CHECK(g.schedule_plan().find("even") != std::string::npos);
    auto ended = g.run_headless(20);
    CHECK(ended.state<screen>() == screen::title);   // where the run ended

    const std::vector<entry> want{
        {'e', screen::title, 0},
        {'x', screen::title, 1}, {'e', screen::playing, 1},
        {'e', screen::paused, 4},
        {'x', screen::paused, 7},
        {'x', screen::playing, 9}, {'e', screen::title, 9},
        {'x', screen::paused, 12},
        {'x', screen::playing, 13}, {'e', screen::fading, 13},
        {'x', screen::fading, 16}, {'e', screen::title, 16},
    };
    if (log != want) {
        for (const auto& e : log) std::cerr << e.what << ' ' << static_cast<int>(e.s) << ' ' << e.tick << '\n';
        std::abort();
    }
    const std::vector<screen> want_seen{
        screen::title, screen::title, screen::playing, screen::playing, screen::playing,
        screen::paused, screen::paused, screen::paused, screen::playing, screen::playing,
        screen::title, screen::paused, screen::paused, screen::playing,
        screen::fading, screen::fading, screen::fading, screen::title, screen::title, screen::title};
    CHECK(seen == want_seen);
    CHECK(played == 6);   // ticks 2-4, 8-9, 13
    CHECK(drawn == 11);   // also under the pause: 2-9 and 11-13 (the load put play back below)
    CHECK(checked == 20 && even == 10);
    std::filesystem::remove_all(dir);
}

// Camera rigs: plain values holding their settings and state.
static void camera_rigs() {
    float velocity = 0;
    CHECK(ponko::smooth_damp(0.0f, 10.0f, velocity, 0.0f, 0.1f) == 10.0f);
    ponko::vec2 v2{};
    CHECK(ponko::smooth_damp(ponko::vec2{0, 0}, ponko::vec2{1, 1}, v2, 0.2f, 10.0f).x > 0.99f);
    ponko::vec3 v3{};
    CHECK(ponko::smooth_damp(ponko::vec3{0, 0, 0}, ponko::vec3{1, 1, 1}, v3, 0.2f, 10.0f).z > 0.99f);
    CHECK(std::fabs(ponko::damp(0.0f, 10.0f, 0.5f, 0.5f) - 5.0f) < 1e-4f);
    CHECK(std::fabs(ponko::damp(ponko::vec2{0, 0}, ponko::vec2{4, 0}, 1.0f, 1.0f).x - 2.0f) < 1e-4f);
    CHECK(std::fabs(ponko::damp(ponko::vec3{0, 0, 0}, ponko::vec3{0, 0, 4}, 1.0f, 1.0f).z - 2.0f) < 1e-4f);
    CHECK(ponko::damp_angle(3.0f, -3.0f, 0.1f, 10.0f) > 3.0f);
    ponko::game("c++ camera rigs", 800, 600).physics3d({0, -9.81f, 0}).run_headless(0, [](ponko::ctx& ctx) {
        ponko::follow_camera2d follow;
        follow.look_ahead = {32, 0};
        follow.set_bounds(ponko::rect{{0, 0}, {4000, 600}});
        follow.update(ctx, {500, 300}, 1.0f / 60);
        CHECK(follow.started && follow.has_bounds);
        follow.snap(ctx, {600, 300});
        auto screen = ctx.world_to_screen({600, 300});
        CHECK(screen.x == 400 && ctx.screen_to_world(screen).x == 600);

        ponko::pixel_perfect pixels(320, 180);
        pixels.apply(ctx);
        CHECK(pixels.screen_rect(ctx).max.x - pixels.screen_rect(ctx).min.x == 640);

        ponko::camera_shake shake;
        shake.add_trauma(1);
        shake.update(0.5f);
        CHECK(shake.trauma == 0.5f);
        shake.apply2d(ctx);
        shake.apply3d(ctx);

        ponko::orbit_camera orbit;
        orbit.mouse_controls(ctx);
        orbit.update(ctx, 1.0f / 60);
        auto ground = ctx.screen_to_ground({400, 300});
        CHECK(ground && std::fabs(ground->x) < 1e-3f && ctx.world_to_screen3d(*ground));
        auto ahead = ctx.screen_to_world3d({400, 300}, 2);
        CHECK(std::fabs(ahead.y) < 10);

        ponko::first_person_camera eyes;
        eyes.look({100, 0});
        eyes.update(ctx, {0, 1.7f, 0}, 1.0f / 60);
        CHECK(eyes.yaw < 0 && eyes.flat_right().z > 0); // turned right: right swings toward +Z

        ponko::third_person_camera chase;
        chase.look({0, 10});
        chase.update(ctx, {0, 0, 0}, 1.0f / 60);
        chase.update_physics(ctx, {0, 0, 0}, ponko::query_filter_ex_defaults(), 1.0f / 60);
        CHECK(std::fabs(chase.flat_forward().z + 1) < 1e-5f);
    });
}

// A sprite's flips: the `sprite` struct has no fields for them; world_view reads and sets them.
static void sprite_flips() {
    ponko::world w;
    auto e = w.spawn(ponko::sprite_of(ponko::texture{}));
    CHECK(!w.sprite_flip(e).x && !w.sprite_flip(e).y);   // new sprites are unflipped
    w.set_sprite_flip(e, true, false);
    CHECK(w.sprite_flip(e).x && !w.sprite_flip(e).y);
    // Writing a sprite back keeps the flips.
    auto s = w.get<ponko::sprite>(e);
    s.z = 3;
    w.set(e, s);
    CHECK(w.get<ponko::sprite>(e).z == 3 && w.sprite_flip(e).x);
    w.set_sprite_flip(e, false, true);
    CHECK(!w.sprite_flip(e).x && w.sprite_flip(e).y);
    // No sprite, or a dead entity, throws.
    auto bare = w.spawn();
    throws([&] { w.set_sprite_flip(bare, true, true); });
    throws([&] { (void)w.sprite_flip(bare); });
    w.despawn(e);
    throws([&] { w.set_sprite_flip(e, true, true); });
    throws([&] { (void)w.sprite_flip(e); });
}

// Several cameras: split screens, a minimap's layers, picking through the camera under a point.
static void viewports() {
    CHECK(ponko::split_viewport(2, 1).x == 0.5f && ponko::render_layer(3) == 8u);
    ponko::game("c++ viewports", 800, 400).run_headless(0, [](ponko::ctx& ctx) {
        auto p1 = ctx.camera_view();
        p1.rect = ponko::split_viewport(2, 0);
        p1.layers = ponko::render_layers_all & ~ponko::render_layer(1);
        ctx.set_camera_view(p1);
        ponko::view2d p2;
        p2.rect = ponko::split_viewport(2, 1);
        p2.camera.position = {1000, 0};
        ctx.add_view2d(p2.with_clear({0, 0, 1, 1}));
        ctx.set_view2d(0, p2);
        CHECK(ctx.views2d().size() == 1 && ctx.views2d()[0].has_clear);
        CHECK(ctx.camera_at({410, 20}) == 0 && ctx.camera_at({10, 20}) == -1);
        CHECK(ctx.screen_to_world_at({410, 20}).x == 1010);
        ctx.set_draw_layers(ponko::render_layer(1));
        ctx.remove_view2d(0);
        CHECK(ctx.views2d().empty());

        auto main = ctx.camera3d_view();
        main.rect = ponko::split_viewport(2, 0);
        main.camera.position = {0, 10, 10};
        main.camera.rotation = ponko::quat_from_axis_angle({1, 0, 0}, -0.7853982f);
        ctx.set_camera3d_view(main);
        ponko::view3d map;
        map.camera = main.camera;
        map.camera.position.x = 50;
        map.rect = ponko::split_viewport(2, 1);
        ctx.add_view3d(map.with_post(ctx.post()).with_clear({0, 0, 0, 1}));
        ctx.set_view3d(0, map);
        CHECK(ctx.views3d().size() == 1 && ctx.views3d()[0].has_post);
        CHECK(ctx.camera3d_at({600, 200}) == 0);
        auto ground = ctx.screen_to_ground_at({600, 200});
        CHECK(ground && std::fabs(ground->x - 50) < 1e-2f);
        ctx.remove_view3d(0);
        CHECK(ctx.views3d().empty());

        auto w = ctx.world();
        auto e = w.spawn();
        w.set_render_layers(e, ponko::render_layer(1));
        CHECK(w.render_layers(e) == 2u);
    });
}

// The 3D casts, overlaps and distance queries inside a world().each callback (a ground check for each
// entity a loop visits), refused in each_par, with changing physics still refused inside the loop.
static void physics_queries3d_inside_loops() {
    struct Walker { int id; };
    ponko::entity wall = 0;
    int visited = 0, grounded = 0;
    bool par_refused = false, change_refused = false;
    ponko::game("t", 1, 1)
        .physics3d({0, 0, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 1) return;
            std::vector<PonkoEntity> found;
            std::vector<ponko::hit3d> all;
            std::vector<ponko::penetration3d> pushes;
            ctx.world().each([&](const Walker&) {
                ++visited;
                const auto ray = ctx.cast_ray3d({0, 0, 0}, {1, 0, 0}, 50);
                if (ray && ponko::bits(ray->entity) == wall) ++grounded;
                ctx.cast_ray3d_all({0, 0, 0}, {1, 0, 0}, 50, all);
                CHECK(all.size() == 1);
                CHECK(ctx.cast_sphere3d({0, 0, 0}, 0.5f, {1, 0, 0}, 50));
                CHECK(ctx.cast_box3d({0, 0, 0}, {1, 1, 1}, ponko::quat_identity(), {1, 0, 0}, 50));
                ctx.overlap_sphere3d({10, 0, 0}, 1, found);
                CHECK(found.size() == 1);
                const auto closest = ctx.closest_point3d({0, 0, 0}, 50);
                CHECK(closest && ponko::bits(closest->entity) == wall);
                ctx.penetrations3d(ponko::sphere_collider(1), {8.4f, 0, 0}, ponko::quat_identity(), pushes);
                CHECK(pushes.size() == 1);
                try { ctx.set_gravity3d({0, -9.81f, 0}); } catch (const ponko::error&) { change_refused = true; }
            });
            try {
                ctx.world().each_par([&](const Walker&) { ctx.cast_ray3d({0, 0, 0}, {1, 0, 0}, 50); });
            } catch (const ponko::error&) { par_refused = true; }
        })
        .run_headless(2, [&](ponko::ctx& ctx) {
            auto world = ctx.world();
            wall = world.spawn(ponko::transform3d_at({10, 0, 0}), ponko::fixed_body3d(), ponko::box_collider({2, 20, 20}));
            world.spawn(Walker{1});
            world.spawn(Walker{2});
        });
    CHECK(visited == 2 && grounded == 2);
    CHECK(change_refused && par_refused);
}

// HDR display output from C++: the defaults, the game option, the settings while running, and the
// status headless (no window: SDR, with the reason).
static void hdr_output() {
    auto hdr = ponko::hdr_output_defaults();
    CHECK(!hdr.enabled && hdr.paper_white_nits == 200 && hdr.peak_nits == 0);
    hdr.enabled = true;
    hdr.paper_white_nits = 250;
    ponko::game("c++ hdr", 32, 32).hdr_output(hdr).run_headless(1, [&](ponko::ctx& ctx) {
        CHECK(ctx.hdr_output().enabled && ctx.hdr_output().paper_white_nits == 250);
        auto status = ctx.hdr_status();
        CHECK(!status.active && !status.available && status.encoding == PONKO_HDR_ENCODING_SDR);
        CHECK(status.reason == PONKO_HDR_OFF_HEADLESS && status.headroom == 1);
        auto now = ctx.hdr_output();
        now.peak_nits = 800;
        ctx.set_hdr_output(now);
        CHECK(ctx.hdr_output().peak_nits == 800);
        now.peak_nits = -1;
        throws_kind([&] { ctx.set_hdr_output(now); }, PONKO_ERROR_INVALID);
        CHECK(ctx.hdr_output().peak_nits == 800);
        now = ctx.hdr_output();
        now.max_content_light_nits = 900;
        now.max_frame_average_nits = 250;
        ctx.set_hdr_output(now);
        CHECK(ctx.hdr_output().max_content_light_nits == 900 && ctx.hdr_output().max_frame_average_nits == 250);
        now.max_frame_average_nits = -1;
        throws_kind([&] { ctx.set_hdr_output(now); }, PONKO_ERROR_INVALID);
        CHECK(!ctx.hdr_status().metadata_sent);
    });
}

// The 3D picture's versioned descriptors from C++: post with split toning, depth of field and the sample
// count, blended looks and volumes, soft particles, and cameras with a switch for particles.
static void versioned_render_descriptors() {
    auto day = ponko::post_ex_defaults();
    CHECK(day.struct_size == sizeof(ponko::post_ex) && !day.dof_enabled && day.msaa == 4);
    auto cave = day;
    cave.post.exposure = 1;
    cave.split_toning_shadows = {.35f, .5f, .6f, 1};
    CHECK(ponko::post_lerp(day, cave, .25f).post.exposure == .25f);
    cave.dof_blur = 1;
    throws_kind([&] { (void)ponko::post_lerp(day, cave, .5f); }, PONKO_ERROR_INVALID);
    cave.dof_blur = .01f;
    std::vector<ponko::post_volume> volumes{ponko::post_volume_around({0, 2, -30}, {20, 6, 20}, 4, cave)};
    CHECK(ponko::blend_post_volumes(day, volumes, {0, 2, -30}).post.exposure == 1);
    CHECK(ponko::blend_post_volumes(day, volumes, {0, 2, 20}).post.exposure == 0);
    volumes[0].blend_distance = -1;
    throws_kind([&] { (void)ponko::blend_post_volumes(day, volumes, {0, 2, 20}); }, PONKO_ERROR_INVALID);

    ponko::game("c++ render descriptors", 64, 64).run_headless(1, [&](ponko::ctx& ctx) {
        auto p = ctx.post_ex();
        p.split_toning_highlights = {.65f, .5f, .35f, 1};
        p.dof_enabled = true;
        p.dof_focus_distance = 4;
        p.post.bloom = .3f;
        ctx.set_post(p);
        CHECK(ctx.post_ex().dof_enabled && ctx.post_ex().split_toning_highlights.r == .65f && ctx.post().bloom == .3f);
        p.msaa = 3;
        throws_kind([&] { ctx.set_post(p); }, PONKO_ERROR_INVALID);
        CHECK(ctx.post_ex().msaa == 4);
        // Version 2: thin objects in reflections, off by default, on in the ultra preset only.
        CHECK(!ctx.post_ex().ssr_thin_objects);
        ctx.set_graphics_quality(ponko::graphics_quality_preset(ponko::quality_level::ultra));
        CHECK(ctx.post_ex().ssr_thin_objects);
        CHECK(ponko::graphics_quality_level(ctx.graphics_quality()) == ponko::quality_level::ultra);
        ctx.set_graphics_quality(ponko::graphics_quality_preset(ponko::quality_level::high));
        CHECK(!ctx.post_ex().ssr_thin_objects);
        CHECK(ponko::graphics_quality_level(ctx.graphics_quality()) == ponko::quality_level::high);
        ctx.set_graphics_quality(ponko::graphics_quality_preset(ponko::quality_level::medium));
        CHECK(!ctx.post_ex().ssr_thin_objects);
        // Version 4: auto exposure, off by default; a min above its max is refused.
        p = ctx.post_ex();
        CHECK(!p.auto_exposure && p.auto_exposure_brighten_speed == 1 && p.auto_exposure_darken_speed == 3);
        p.auto_exposure = true;
        p.auto_exposure_center_weight = 1;
        p.auto_exposure_neutral_band = .5f;
        p.auto_exposure_correction = .75f;
        p.auto_exposure_proportional = true;
        ctx.set_post(p);
        auto adapted = ctx.post_ex();
        CHECK(adapted.auto_exposure && adapted.auto_exposure_center_weight == 1);
        CHECK(adapted.auto_exposure_neutral_band == .5f && adapted.auto_exposure_correction == .75f);
        CHECK(adapted.auto_exposure_proportional);
        p.auto_exposure_max = -5;
        throws_kind([&] { ctx.set_post(p); }, PONKO_ERROR_INVALID);
        CHECK(ctx.post_ex().auto_exposure_max == 4);

        auto e = ctx.world().spawn(ponko::transform3d_at({0, 1, 0}));
        ctx.set_particle_emitter3d(e, ponko::particle_settings().rate(40).softness(1.5f));
        throws_kind([&] { ctx.set_particle_emitter3d(e, ponko::particle_settings().softness(-1)); }, PONKO_ERROR_INVALID);

        auto camera = ctx.camera3d_ex();
        CHECK(camera.particles && !camera.occlusion_culling);
        camera.occlusion_culling = true;
        ctx.set_camera3d(camera);
        CHECK(ctx.camera3d_ex().occlusion_culling && ctx.occlusion_culling());
        CHECK(ponko::camera3d_ex_of(ctx.camera3d()).particles);
        camera.camera.far_plane = camera.camera.near_plane;
        throws_kind([&] { ctx.set_camera3d(camera); }, PONKO_ERROR_INVALID);

        auto screen = ctx.create_render_target(64, 64);
        auto monitor = ponko::target_camera_ex_of(ponko::target_camera_of(ctx.camera3d(), screen));
        CHECK(monitor.particles);
        CHECK(monitor.debug_draw == static_cast<std::uint32_t>(ponko::camera_debug_draw::as_default));
        monitor.particles = false;
        monitor.debug_draw = static_cast<std::uint32_t>(ponko::camera_debug_draw::on);
        ctx.set_target_cameras_ex({monitor});
        CHECK(!ctx.target_camera_ex(0).particles && ctx.target_cameras().size() == 1);
        CHECK(ctx.target_camera_ex(0).debug_draw == static_cast<std::uint32_t>(ponko::camera_debug_draw::on));
        throws_kind([&] { (void)ctx.target_camera_ex(1); }, PONKO_ERROR_INVALID);
        ctx.set_target_cameras_ex({});
        CHECK(ctx.target_cameras().empty());
    });
}

static void draw_space_names_the_coordinates() {
    auto params = ponko::draw_defaults();
    params.z = 7.0f;
    CHECK(!params.screen);
    auto screen = ponko::with_space(params, ponko::draw_space::screen);
    CHECK(screen.screen && screen.z == 7.0f);
    CHECK(!ponko::with_space(screen, ponko::draw_space::world).screen);
}

// Behaviour trees and brains: errors, the blackboard, parameters, reports, the trace, utility helpers.
static void behavior_trees() {
    bool threw = false;
    try {
        ponko::ai::behavior_tree bad(R"({"root": {"sequense": []}})");
    } catch (const ponko::error& e) {
        threw = std::string(e.what()).find("root: no node kind") != std::string::npos;
    }
    if (!threw) std::abort();
    ponko::ai::behavior_tree tree(R"({"root": {"sequence": [{"do": "aim", "time": 0.5}, {"do": "fire"}]}})");
    if (tree.size() != 3) std::abort();
    ponko::ai::brain b;
    const auto aim = ponko::ai::key("aim"), fire = ponko::ai::key("fire"), time = ponko::ai::key("time");
    const auto ammo = ponko::ai::key("ammo"), loaded = ponko::ai::key("loaded");
    b.set_num(ammo, 3);
    b.set_flag(loaded, true);
    if (b.num(ammo).value_or(0) != 3 || !b.flag(loaded).value_or(false) || b.num(loaded)) std::abort();
    if (b.action() != 0) std::abort();
    b.think(tree, 0, 0.1f);
    if (!b.doing(aim) || !b.started() || b.param(time).value_or(0) != 0.5f) std::abort();
    if (ponko::ai::key_name(aim) != "aim") std::abort();
    b.succeed();
    if (b.status() != ponko::ai::status::success) std::abort();
    b.think(tree, 1, 0.1f);
    if (!b.doing(fire)) std::abort();
    if (b.trace() != "> sequence\n  + do aim (time: 0.5)\n  > do fire\n") {
        std::fprintf(stderr, "trace: %s", b.trace().c_str());
        std::abort();
    }
    if (b.blackboard_json() != R"({"ammo":3.0,"loaded":true})") {
        std::fprintf(stderr, "blackboard: %s\n", b.blackboard_json().c_str());
        std::abort();
    }
    if (ponko::ai::curve(PONKO_AI_CURVE_QUADRATIC, 0.5f) != 0.25f) std::abort();
    if (ponko::ai::combine({0.5f, 0.5f}) != 0.390625f) std::abort();

    // Subtrees by name, a signal that ends a wait, and a brain saved and read back mid-wait.
    ponko::ai::behavior_tree knock(R"({"root": {"do": "knock"}})");
    ponko::ai::behavior_tree guest(R"({"root": {"sequence": [{"wait_for": "door"}, {"wait": 1}, {"subtree": "knock"}]}})",
                                   {{"knock", &knock}});
    ponko::ai::brain g;
    g.set_seed(5);
    g.think(guest, 0, 0.1f);
    if (g.action() != 0) std::abort();
    g.signal(ponko::ai::key("door"));
    if (!g.due(0, 1)) std::abort();
    for (std::uint64_t tick = 1; tick < 4; ++tick) g.think(guest, tick, 0.1f);
    const std::string saved = g.save_json();
    ponko::ai::brain back = ponko::ai::brain::load_json(saved);
    if (back.save_json() != saved) std::abort();
    // The wait began at tick 1 and ends at its tick 11, whatever the game's ticks are now.
    for (std::uint64_t tick = 500; tick < 507; ++tick) back.think(guest, tick, 0.1f);
    if (back.action() != 0) std::abort();
    back.think(guest, 507, 0.1f);
    if (!back.doing(ponko::ai::key("knock"))) {
        std::fprintf(stderr, "after the save: %s", back.trace().c_str());
        std::abort();
    }
    bool cycle = false;
    try {
        ponko::ai::behavior_tree a(R"({"root": {"subtree": "a"}})");
        ponko::ai::behavior_tree loop(R"({"root": {"subtree": "a"}})", {{"a", &a}});
    } catch (const ponko::error& e) {
        cycle = std::string(e.what()).find("subtree cycle: a -> a") != std::string::npos;
    }
    if (!cycle) std::abort();
}

// Several actions at once on a native brain; world brains run by ai::think, woken by signals sent from C++.
static void world_brains() {
    namespace ai = ponko::ai;
    const auto move = ai::key("move"), aim = ai::key("aim"), spread = ai::key("spread");
    ai::behavior_tree soldier(R"({"root": {"parallel": [{"do": "move"}, {"do": "aim", "spread": 0.5}]}})");
    ai::brain b;
    b.think(soldier, 0, 0.1f);
    CHECK(b.action_at(0) == move && b.action_at(1) == aim && b.action_at(2) == 0);
    CHECK(b.doing(aim) && b.started_action(aim) && b.action_param(aim, spread).value_or(0) == 0.5f);
    b.succeed_action(aim);
    b.fail_action(ai::key("dance"));   // not doing it: nothing
    b.think(soldier, 1, 0.1f);
    CHECK(b.doing(move) && !b.doing(aim) && !b.started_action(move));

    std::vector<ponko::entity> guards;
    std::vector<std::pair<std::uint64_t, std::uint64_t>> seen;
    ponko::game("world brains", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 3) ai::signal_entity(ctx, guards[0], ai::key("alarm"), guards[1]);
            if (ctx.sim_tick() == 6) ai::signal(ctx, ai::every_brain, ai::key("alarm"));
        }, "signals")
        .sim_system(ai::think, "think")
        .sim_system([&](ponko::ctx& ctx) {
            seen.emplace_back(ai::action(ctx, guards[0]), ai::action(ctx, guards[1]));
            CHECK(ai::doing(ctx, guards[0], move) == (ctx.sim_tick() >= 3));
            if (ctx.sim_tick() == 3) {
                CHECK(ai::started(ctx, guards[0], aim) && ai::param(ctx, guards[0], aim, spread).value_or(0) == 0.5f);
                ai::finish(ctx, guards[0], aim, ai::status::success);
                throws([&] { ai::finish(ctx, guards[1], aim, ai::status::success); });
            }
        }, "act")
        .run_headless(8, [&](ponko::ctx& ctx) {
            ai::add_tree(ctx, "guard", ai::behavior_tree(R"({"root": {"sequence": [
                {"wait_for": "alarm"}, {"parallel": [{"do": "move"}, {"do": "aim", "spread": 0.5}]}
            ]}})"));
            throws([&] { ai::load_tree(ctx, "ai/missing.json"); });
            for (int i = 0; i < 2; ++i) {
                const ponko::entity e = ctx.world().spawn();
                ai::add_brain(ctx, e, "guard", 100);
                guards.push_back(e);
            }
            ai::set_num(ctx, guards[0], ai::key("health"), 0.5f);
            ai::set_flag(ctx, guards[0], ai::key("alert"), true);
            ai::set_vec2(ctx, guards[0], ai::key("p2"), {1, 2});
            ai::set_vec3(ctx, guards[0], ai::key("p3"), {1, 2, 3});
            ai::set_entity(ctx, guards[0], ai::key("buddy"), guards[1]);
            CHECK(ai::num(ctx, guards[0], ai::key("health")).value_or(0) == 0.5f);
            CHECK(ai::flag(ctx, guards[0], ai::key("alert")).value_or(false));
            CHECK(!ai::num(ctx, guards[0], ai::key("alert")));
            ai::signal_num(ctx, ai::every_brain, ai::key("noise"), 1.0f);
            ai::signal_vec3(ctx, ai::every_brain, ai::key("noise"), {0, 0, 0});
        });
    // The first guard hears the alarm at tick 3, the second at 6; the aim ends at 4.
    CHECK(seen.size() == 8);
    CHECK(seen[2].first == 0 && seen[3].first == move && seen[3].second == 0);
    CHECK(seen[5].second == 0 && seen[6].second == move);
}

// World brains inside loops: ai::each and ai::query visit each brain and blackboard with the entity's components.
static void world_brains_in_loops() {
    namespace ai = ponko::ai;
    struct Spot { float x, y; };
    const auto alert = ai::key("alert"), chase = ai::key("chase"), speed = ai::key("speed");
    const auto at = ai::key("at"), buddy = ai::key("buddy"), p3 = ai::key("p3");
    int chases = 0, started = 0, rows_seen = 0;
    float seen_speed = 0;
    std::vector<ponko::entity> guards;
    ponko::game("brain loops", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {            // senses, on all cores
            ai::query_par<const Spot>(ctx, [&](ponko::chunk<const Spot> chunk, ai::rows brains) {
                auto [spot] = chunk.columns();
                for (std::size_t i = 0; i < chunk.size(); ++i) {
                    brains.blackboard(i).set_flag(alert, true);
                    brains.blackboard(i).set_vec2(at, {spot[i].x, spot[i].y});
                }
            });
        }, "senses")
        .sim_system(ai::think, "think")
        .sim_system([&](ponko::ctx& ctx) {            // act, row by row
            ai::each<Spot>(ctx, [&](ponko::entity e, ai::brain_row brain, ai::blackboard_row board, Spot& spot) {
                ++rows_seen;
                CHECK(board.flag(alert).value_or(false) && board.get_vec2(at).value_or(ponko::vec2{}).x == spot.x);
                CHECK(board.get_entity(buddy).value_or(0) == (e == guards[0] ? guards[1] : 0));
                CHECK(!board.get_vec3(at) && !board.num(at));
                if (!brain.doing(chase)) return;
                ++chases;
                if (brain.started()) ++started;
                seen_speed = brain.param(0, speed).value_or(0);
                spot.x += 1;
                brain.finish(chase, ai::status::success);
                throws([&] { brain.finish(ai::key("dance"), ai::status::success); });   // not doing it
            });
            CHECK(!ai::get_vec2(ctx, guards[0], p3) && ai::get_vec3(ctx, guards[0], p3).value_or(ponko::vec3{}).z == 3);
        }, "act")
        .run_headless(4, [&](ponko::ctx& ctx) {
            ai::add_tree(ctx, "guard", ai::behavior_tree(R"({"root": {"sequence": [
                {"check": "alert"}, {"do": "chase", "speed": 2.5}
            ]}})"));
            for (int i = 0; i < 3; ++i) {
                const ponko::entity e = ctx.world().spawn(Spot{float(i), 0});
                ai::add_brain(ctx, e, "guard");
                guards.push_back(e);
            }
            ctx.world().spawn(Spot{9, 9});   // no brain: never visited
            ai::set_entity(ctx, guards[0], buddy, guards[1]);
            ai::set_vec3(ctx, guards[0], p3, {1, 2, 3});
            CHECK(ai::get_entity(ctx, guards[0], buddy).value_or(0) == guards[1]);
            CHECK(!ai::get_entity(ctx, guards[1], buddy));
        });
    // Chase at ticks 0 and 2 (reported done each time; the tree starts over a think later).
    CHECK(rows_seen == 12 && chases == 6 && started == 6 && seen_speed == 2.5f);

    ai::brain b;
    b.set_entity(buddy, 7);
    b.set_vec2(at, {1, 2});
    b.set_vec3(p3, {1, 2, 3});
    CHECK(b.get_entity(buddy).value_or(0) == 7 && b.get_vec2(at).value_or(ponko::vec2{}).y == 2);
    CHECK(b.get_vec3(p3).value_or(ponko::vec3{}).z == 3 && !b.get_vec3(at) && !b.get_entity(p3));
}

// Brain rows in typed loops (gl#190): each and each_par take ai::brain_row and ai::blackboard_row beside
// the components, in any order and with filters; rows woken and signalled from the parallel loop.
static void brain_rows_in_typed_loops() {
    namespace ai = ponko::ai;
    struct Spot { float x, y; };
    struct Gate { int open; };
    const auto alert = ai::key("alert"), chase = ai::key("chase"), idle = ai::key("idle"), door = ai::key("door");
    const auto at = ai::key("at"), enter = ai::key("enter");
    std::vector<ponko::entity> guards, guests;
    int rows_seen = 0, gates_seen = 0;
    std::size_t brains_counted = 0;
    ponko::game("brain rows", 1, 1)
        .sim_system([&](ponko::ctx& ctx) {            // senses, on all cores, from tick 1
            if (ctx.sim_tick() != 1) return;
            ctx.world().each_par([&](ponko::entity e, const Spot& spot, ai::blackboard_row board, ai::brain_row brain) {
                board.set_flag(alert, true);
                board.set_vec2(at, {spot.x, spot.y});
                // Guards with an even index think at once; the others not for a million ticks.
                if ((e & 1) == 0) brain.wake();
            });
            ctx.world().each_par<ponko::with<Gate>>([&](ai::brain_row brain) { brain.signal(door); });
        }, "senses")
        .sim_system(ai::think, "think")
        .sim_system([&](ponko::ctx& ctx) {            // looks, row by row
            if (ctx.sim_tick() != 1) return;
            ctx.world().each([&](ponko::entity e, ai::brain_row brain, const Spot& spot, ai::blackboard_row board) {
                ++rows_seen;
                CHECK(board.get_vec2(at).value_or(ponko::vec2{}).x == spot.x);
                CHECK(brain.action() == ((e & 1) == 0 ? chase : idle));
            });
            ctx.world().each<ponko::with<Gate>>([&](ai::brain_row brain) {
                ++gates_seen;
                CHECK(brain.doing(enter));
            });
            brains_counted = ctx.world().count<ai::brain_row>();
        }, "looks")
        .run_headless(2, [&](ponko::ctx& ctx) {
            ai::add_tree(ctx, "guard", ai::behavior_tree(R"({"root": {"selector": [
                {"sequence": [{"check": "alert"}, {"do": "chase"}]}, {"do": "idle"}
            ]}})"));
            ai::add_tree(ctx, "guest", ai::behavior_tree(R"({"root": {"sequence": [
                {"wait_for": "door"}, {"do": "enter"}
            ]}})"));
            for (int i = 0; i < 400; ++i) {
                const ponko::entity e = ctx.world().spawn(Spot{float(i), 1});
                ai::add_brain(ctx, e, "guard", 1000000);
                guards.push_back(e);
            }
            for (int i = 0; i < 3; ++i) {
                const ponko::entity e = ctx.world().spawn(Gate{0});
                ai::add_brain(ctx, e, "guest", 1000000);
                guests.push_back(e);
            }
            ctx.world().spawn(Spot{9, 9});   // no brain: never visited
        });
    CHECK(rows_seen == 400 && gates_seen == 3 && brains_counted == 403);
}

// A lossy, reordering loopback link (gl#190), stepped on the endpoints' own clocks: the reliable lane gets
// every message through in order, the unreliable one loses some, the same ones on every run.
static void lossy_loopback_links() {
    struct heard { std::vector<std::uint32_t> reliable, unreliable; int frames = 0; };
    auto run = [](const ponko::loopback_link& link) {
        auto nets = ponko::net_messages::loopback(2, link);
        heard h;
        std::uint64_t peer = 0;
        bool host_saw = false, joined = false;
        std::uint32_t sent = 0;
        for (; h.frames < 5000 && h.reliable.size() < 100; ++h.frames) {
            nets[0].poll_elapsed(1.0 / 60);
            nets[1].poll_elapsed(1.0 / 60);
            while (auto e = nets[0].next_event()) if (e->kind == PONKO_MESSAGE_CONNECTED) { peer = e->peer; host_saw = true; }
            while (auto e = nets[1].next_event()) {
                if (e->kind == PONKO_MESSAGE_CONNECTED) joined = true;
                if (e->kind != PONKO_MESSAGE) continue;
                std::uint32_t n = 0;
                std::memcpy(&n, e->bytes.data(), sizeof n);
                (e->on == PONKO_LANE_RELIABLE ? h.reliable : h.unreliable).push_back(n);
            }
            if (host_saw && joined && sent < 100) {
                nets[0].send(peer, PONKO_LANE_RELIABLE, &sent, sizeof sent);
                nets[0].send(peer, PONKO_LANE_UNRELIABLE, &sent, sizeof sent);
                ++sent;
            }
        }
        return h;
    };
    auto link = ponko::loopback_link_defaults();
    CHECK(link.loss == 0 && link.delay == 0 && link.jitter == 0 && link.seed == 0);
    link.loss = 0.2;
    link.delay = 0.03;
    link.jitter = 0.05;
    link.seed = 3;
    const heard lossy = run(link);
    std::vector<std::uint32_t> all(100);
    for (std::uint32_t i = 0; i < 100; ++i) all[i] = i;
    CHECK(lossy.reliable == all);
    CHECK(lossy.unreliable.size() >= 50 && lossy.unreliable.size() < 100);
    const heard again = run(link);
    CHECK(again.unreliable == lossy.unreliable && again.frames == lossy.frames);
    // Negative control: a perfect link loses nothing and is done sooner.
    const heard perfect = run(ponko::loopback_link_defaults());
    CHECK(perfect.unreliable == all && perfect.frames < lossy.frames);
    link.loss = 1.5;
    throws([&] { ponko::net_messages::loopback(2, link); });
    auto nets = ponko::net_messages::loopback(2, ponko::loopback_link_defaults());
    throws([&] { nets[0].poll_elapsed(-1); });
}

// The pointer, the wheel, the sounds started, quitting and zoom_at, headless; a button that closes its screen.
static void headless_play() {
    ponko::game("headless play", 800, 600).run_headless(0, [](ponko::ctx& ctx) {
        ctx.feed_input(ponko::input_event::mouse_move({400, 300}));
        ctx.feed_input(ponko::input_event::wheel({0, -2}));
        CHECK(ctx.mouse_pos().x == 400 && ctx.mouse_pos().y == 300 && ctx.mouse_wheel().y == -2);
        throws([&] { ctx.feed_input(ponko::input_event::mouse_move({NAN, 0})); });

        CHECK(ctx.sounds_started().empty());
        const std::vector<float> beep(100, 0.0f);
        const ponko::sound s = ctx.create_sound(8000, beep.data(), beep.size());
        auto params = ponko::sound_defaults();
        params.volume = 0.5f;
        const ponko::playing a = ctx.play_sound(s, params), b = ctx.play_sound(s);
        const auto started = ctx.sounds_started();
        CHECK(started.size() == 2 && a.id != b.id);
        CHECK(started[0].playing.id == a.id && started[0].sound.id == s.id && started[0].volume == 0.5f);
        CHECK(started[1].playing.id == b.id && started[1].volume == 1.0f && started[1].bus.index == 0);

        ctx.set_camera({{0, 0}, 1});
        ctx.camera_zoom_at({800, 600}, 2);
        CHECK(ctx.camera().zoom == 2 && ctx.screen_to_world({800, 600}).x == 800);
        throws([&] { ctx.camera_zoom_at({0, 0}, 0); });
        ctx.camera_fit({{0, 0}, {100, 100}}, {{0, 0}, {300, 400}});
        CHECK(ctx.camera().zoom == 3);

        CHECK(!ctx.quit_requested());
        ctx.quit();
        CHECK(ctx.quit_requested());

        namespace u = ponko::ui;
        auto ui = ctx.ui_retained();
        const auto menu = ui.add_panel(u::none, u::layout().column().size(300, 200));
        const auto back = ui.add_button(menu, "Back", u::layout().size(120, 40));
        CHECK(!ui.closes_screen(back));
        ui.set_closes_screen(back);
        CHECK(ui.closes_screen(back));
        ui.set_initial_focus(back);
        ui.push_modal(menu);
        auto enter = u::default_input();
        enter.confirm = true;
        ui.frame({800, 600}, enter);
        const auto events = ui.events();
        CHECK(events.size() == 2 && events[0].kind == u::event_kind::clicked && events[0].node == back);
        CHECK(events[1].kind == u::event_kind::screen_popped && events[1].node == menu && !ui.top_screen());
        ui.set_closes_screen(back, false);
        CHECK(!ui.closes_screen(back));
    });
}

// Controllers: hot-plug edges, rumble, motion, the last used device, players and prompts.
static void controllers() {
    ponko::game("controllers", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ponko::action_map map;
        map.set("jump", ponko::action::button({ponko::action_binding::key(PONKO_KEY_SPACE),
                                               ponko::action_binding::button(ponko::gamepad{0}, PONKO_GAMEPAD_SOUTH)}));
        ctx.set_actions(map);
        CHECK(ctx.last_device() == ponko::input_device::keyboard_mouse());
        CHECK(ctx.action_glyphs("jump").label() == "Space");

        ctx.feed_input(ponko::input_event::connected(ponko::gamepad{0}));
        CHECK(ctx.gamepads_connected().size() == 1 && ctx.gamepads_disconnected().empty());
        CHECK(ctx.gamepad_info(ponko::gamepad{0}).has_value() && !ctx.gamepad_info(ponko::gamepad{3}));
        CHECK(ctx.gamepad_name(ponko::gamepad{0}).empty());
        ctx.set_gamepad_family(ponko::gamepad{0}, ponko::controller_family::playstation);
        ctx.feed_input(ponko::input_event::button(ponko::gamepad{0}, PONKO_GAMEPAD_START, true));
        CHECK(ctx.last_device() == ponko::input_device::of(ponko::gamepad{0}) && ctx.last_device_changed());
        CHECK(ctx.action_glyphs("jump").label() == "Cross");
        CHECK(ctx.action_glyphs_for("jump", ponko::input_device::keyboard_mouse()).label() == "Space");

        ctx.rumble(ponko::gamepad{0}, {1.0f, 0.5f, 0, 0, 1.0f});
        CHECK(ctx.rumble_levels(ponko::gamepad{0}).strong == 1.0f);
        ctx.stop_rumble(ponko::gamepad{0});
        CHECK(ctx.rumble_levels(ponko::gamepad{0}).strong == 0.0f);

        auto controller = ponko::gamepad{0};
        const auto extras = ctx.gamepad_extras(controller);
        CHECK(!extras.light && !extras.player_leds && !extras.touchpad && !extras.adaptive_triggers);
        CHECK(!ctx.gamepad_touchpad(controller) && !ctx.gamepad_touchpad_event(0));
        ctx.set_gamepad_light(controller, {1.0f, 0.5f, 0.0f, 1.0f});
        ctx.set_gamepad_player_leds(controller, std::nullopt);
        ctx.set_gamepad_trigger_effects(controller, ponko::trigger_effect::resistance(3, 4),
                                       ponko::trigger_effect::off());
        ctx.feed_input(ponko::input_event::button(controller, PONKO_GAMEPAD_TOUCHPAD, true));
        CHECK(ctx.gamepad_pressed(controller, PONKO_GAMEPAD_TOUCHPAD));

        CHECK(!ctx.gamepad_motion(ponko::gamepad{0}));
        ctx.feed_gamepad_motion(ponko::gamepad{0}, {{0, 1, 0}, {0, 9.81f, 0}});
        CHECK(ctx.gamepad_motion(ponko::gamepad{0})->gyro.y == 1.0f);

        auto pad = ctx.join_pressed(PONKO_GAMEPAD_START);
        CHECK(pad && pad->slot == 0);
        auto player = ctx.free_player();
        CHECK(player && *player == 0);
        ctx.assign_player(*player, ponko::input_device::of(*pad));
        CHECK(ctx.player_connected(0) && ctx.player_device(0) == ponko::input_device::of(*pad));
        CHECK(!ctx.join_pressed(PONKO_GAMEPAD_START));
        ctx.set_action("start", ponko::action::button({ponko::action_binding::button(ponko::any_gamepad, PONKO_GAMEPAD_START)}));
        CHECK(ctx.action_down("start") && ctx.player(0).action_down("start"));
        CHECK(!ctx.player(1).action_down("start") && !ctx.player(1).connected());
        CHECK(ctx.player(0).action_glyphs("start").size() == 1);
        ctx.set_player_action(0, "start", ponko::action::button({ponko::action_binding::button(ponko::any_gamepad, PONKO_GAMEPAD_SELECT)}));
        CHECK(ctx.action_down("start") && !ctx.player(0).action_down("start"));
        ctx.assign_player(1, ponko::input_device::keyboard_right());
        CHECK(ctx.player_device(1) == ponko::input_device::keyboard_right());
        ctx.unassign_player(1);
        ctx.unassign_player(0);
        CHECK(!ctx.player_device(0));

        ponko::glyph_atlas atlas(32);
        std::uint32_t w = 0, h = 0;
        CHECK(atlas.pixels(w, h) != nullptr && w == 32 * 16);
        auto jump = ctx.action_glyphs("jump");
        CHECK(atlas.region(*jump.begin()).max.x - atlas.region(*jump.begin()).min.x == 32);
        CHECK(ctx.glyph_texture(atlas).width == w);
        CHECK(ctx.draw_prompt(atlas, {8, 8}, 32, jump, nullptr) >= 32);
        CHECK(ponko::glyph_label(*jump.begin()) == "Cross");
    });
}

// Key labels on the player's keyboard layout (gl#237): a key's and a glyph's label, the change
// edge and a layout set from C++, over three ticks of a headless game.
static void key_labels() {
    int tick = 0;
    ponko::game("key labels", 1, 1).sim_system([&](ponko::ctx& ctx) {
        const ponko::glyph w{PONKO_GLYPH_KEY, 0, PONKO_KEY_W};
        if (tick == 0) {
            CHECK(!ctx.key_labels_changed());
            CHECK(ctx.key_label(PONKO_KEY_W) == "W" && ctx.key_label(PONKO_KEY_SPACE) == "Space");
            ctx.set_key_labels({{PONKO_KEY_W, 'z'}, {PONKO_KEY_A, 'q'}, {PONKO_KEY_NUM_2, 0xE9}});
            CHECK(ctx.key_labels_changed());
            CHECK(ctx.key_label(PONKO_KEY_W) == "Z" && ctx.key_label(PONKO_KEY_NUM_2) == "\xC3\x89");
            CHECK(ctx.layout_glyph_label(w) == "Z" && ponko::glyph_label(w) == "W");
        } else if (tick == 1) {
            CHECK(!ctx.key_labels_changed());
            bool refused = false;
            try { ctx.set_key_labels({{9999u, 'a'}}); } catch (const ponko::error&) { refused = true; }
            CHECK(refused && ctx.key_label(PONKO_KEY_W) == "Z");
            ctx.set_key_labels(nullptr, 0);  // a US keyboard again
            CHECK(ctx.key_labels_changed() && ctx.key_label(PONKO_KEY_W) == "W");
        }
        ++tick;
    }).run_headless(3);
    CHECK(tick == 3);
}

// Native parity, round 5 (gl#157) through the wrapper: crash reports, touch looks and the player's
// layout, trackpad gestures, camera targets with kept rigs, the window restored before setup,
// spectrum seas and sliced loaders.
namespace round5 {
// A sliced loader's state: counts the '#' of a file, 64 bytes a step.
struct walls {
    std::vector<std::uint8_t> bytes;
    std::size_t at = 0, count = 0;
    bool step() {
        const std::size_t end = std::min(at + 64, bytes.size());
        for (; at < end; ++at) count += bytes[at] == '#';
        return at == bytes.size();
    }
};
}

static void native_parity_round5() {
    // Crash reports: the version and the hook, an error report, the saved list.
    std::vector<std::string> seen;
    ponko::game("c++ crash", 1, 1)
        .data_dir("ponko-cpp-batch5")
        .crash_reports(ponko::crash_mode::on, "2.0.1", [&](const ponko::crash_report& r) {
            seen.push_back(std::string(r.message) + "|" + r.game_version + "|" + std::to_string(r.kind));
        })
        .run_headless(0, [&](ponko::ctx& ctx) {
            CHECK(ponko::report_crash("the level file is damaged"));
            CHECK(seen.size() == 1 && seen[0] == "the level file is damaged|2.0.1|1");
            const auto names = ctx.saved_crash_reports();
            CHECK(!names.empty());
            const auto text = ctx.storage_read_text(names[0].c_str());
            CHECK(text && text->find("game version: 2.0.1") != std::string::npos);
            ctx.storage_delete(names[0].c_str());
        });
    ponko::game("c++ crash off", 1, 1).crash_reports(ponko::crash_mode::off).run_headless(0, [](ponko::ctx&) {
        CHECK(!ponko::report_crash("not written"));
    });
    CHECK(seen.size() == 1);

    // Touch: a look for every control and one for jump, jump placed; edit mode; the layout.
    ponko::game("c++ touch layout", 960, 540).data_dir("ponko-cpp-batch5").run_headless(0, [](ponko::ctx& ctx) {
        ponko::touch_style look;
        CHECK(look.size == 1);
        look.size = 1.2f;
        ponko::touch_style red;
        red.button = {1, 0.2f, 0.2f, 0.4f};
        ctx.set_touch_controls(ponko::touch_controls()
                                   .show(ponko::touch_show::always)
                                   .stick("move")
                                   .button("jump", "A")
                                   .style(look)
                                   .control_style("jump", red)
                                   .place("jump", ponko::touch_place({0.75f, 1}, {0, -60})));
        const auto jump = ctx.touch_control_center("jump");
        CHECK(jump && jump->x == 720 && jump->y == 480);
        ponko::touch_style bad;
        bad.size = 0;
        throws_invalid([&] { ctx.set_touch_controls(ponko::touch_controls().button("jump", "A").style(bad)); }, "size");
        ctx.set_touch_controls(ponko::touch_controls()
                                   .show(ponko::touch_show::always)
                                   .stick("move")
                                   .button("jump", "A")
                                   .place("jump", ponko::touch_place({0.75f, 1}, {0, -60})));

        ctx.edit_touch_controls(true);
        CHECK(ctx.editing_touch_controls());
        const ponko::vec2 to{jump->x - 300, jump->y};
        ctx.feed_touch(1, ponko::touch_phase::started, *jump);
        ctx.feed_touch(1, ponko::touch_phase::moved, to);
        ctx.feed_touch(1, ponko::touch_phase::ended, to);
        ctx.edit_touch_controls(false);
        const auto moved = ctx.touch_control_center("jump");
        CHECK(moved && moved->x == to.x && moved->y == to.y);
        CHECK(ctx.touch_layout_control("jump").placed);

        ctx.set_touch_layout(1.5f, 0.5f);
        CHECK(ctx.touch_layout_size() == 1.5f && ctx.touch_layout_opacity() == 0.5f);
        const std::string json = ctx.touch_layout_json();
        CHECK(json.find("jump") != std::string::npos);
        ctx.reset_touch_layout();
        CHECK(!ctx.touch_layout_control("jump").placed && ctx.touch_layout_size() == 1);
        ctx.set_touch_layout_json(json.c_str());
        CHECK(ctx.touch_layout_control("jump").placed);
        ctx.forget_touch_layout_control("jump");
        ponko::touch_adjust bigger{};
        bigger.size = 1.25f;
        ctx.set_touch_layout_control("move", bigger);
        CHECK(ctx.touch_layout_control("move").size == 1.25f);
        ctx.save_touch_layout();
        ctx.restore_touch_layout();
        CHECK(ctx.touch_layout_control("move").size == 1.25f);
        // The engine's own arrange screen: edit mode at once.
        ctx.arrange_touch_controls();
        CHECK(ctx.editing_touch_controls());
    });
    // A trackpad pinch is the same gesture as two fingers, from no touch device.
    ponko::game("c++ trackpad", 960, 540).run_headless(0, [](ponko::ctx& ctx) {
        ctx.feed_trackpad(ponko::gesture::pinch, ponko::touch_phase::started, 0.25f);
        CHECK(ctx.pinch_scale() == 1.25f && !ctx.touch_device());
    });
    ponko::input_scenario scenario;
    scenario.trackpad(2, ponko::gesture::rotate, ponko::touch_phase::moved, 0.5f);
    CHECK(scenario.to_json().find("trackpad") != std::string::npos);

    // A kept rig follows the marked entity with no camera code.
    ponko::entity hero = 0;
    std::optional<ponko::follow_camera2d> last;
    std::optional<ponko::entity> target;
    ponko::game("c++ camera target", 640, 360)
        .headless_frames(true)
        .late_system([&](ponko::ctx& ctx) {
            last = ponko::follow_camera2d::kept(ctx);
            target = ctx.camera_target();
        })
        .run_headless(3, [&](ponko::ctx& ctx) {
            ponko::follow_camera2d().keep(ctx);
            ponko::transform2d at{};
            at.position = {500, 200};
            at.scale = {1, 1};
            hero = ctx.world().spawn(at);
            ctx.set_camera_target(hero);
            ctx.set_camera_area(hero, {4000, 4000}, 0.4f);
            throws([&] { ctx.set_camera_area(hero, {-1, 5}); });
            CHECK(!ctx.day_clock());
            auto clock = ponko::day_clock_default();
            clock.day = 30;
            ctx.set_day_clock(clock);
            CHECK(ctx.day_clock()->day == 30 && ponko::day_clock_season(clock) == 1);
            CHECK(ponko::day_clock_day_of_season(clock) == 3 && ponko::day_clock_year(clock) == 1);
            CHECK(ponko::day_clock_dark(ponko::day_clock_skip_to(clock, 23)) == 1.0f);
            ctx.set_day_clock(std::nullopt);
            CHECK(!ctx.day_clock());
            ctx.set_tileset_picture("ground", nullptr);
            throws([&] { ctx.set_tileset_picture("ground", "no such.png"); });
            CHECK(!ctx.view_model());
            auto lens = ctx.view_model_defaults();
            lens.fov_y = 0.8f;
            ctx.set_view_model(lens);
            CHECK(ctx.view_model()->fov_y == 0.8f);
            const auto item = ctx.world().spawn(ponko::transform3d_at({0, 0, 0}));
            CHECK(!ctx.held_item(item));
            ctx.set_held_item(item, ponko::transform3d_at({0.5f, 0, -1}));
            CHECK(ctx.held_item(item)->position.z == -1.0f);
            ctx.set_held_item(item, std::nullopt);
            ctx.set_view_model(std::nullopt);
            CHECK(!ctx.held_item(item) && !ctx.view_model());
            CHECK(!ponko::orbit_camera::kept(ctx));
            ponko::orbit_camera().keep(ctx);
            ponko::orbit_camera::remove_kept(ctx);
            CHECK(!ponko::orbit_camera::kept(ctx));
        });
    CHECK(target == hero && last && last->started);
    CHECK(std::fabs(last->center.x - 500) < 1e-3f && std::fabs(last->center.y - 200) < 1e-3f);

    // The saved window size is there before setup when restored.
    auto window_size = [](bool restore, bool save) {
        ponko::vec2 size{};
        ponko::game("c++ restore", 800, 600).data_dir("ponko-cpp-batch5").restore_window_settings(restore)
            .run_headless(0, [&](ponko::ctx& ctx) {
                size = ctx.window_properties().size;
                if (save) { ctx.window_set_size({1024, 768}); ctx.window_save_settings(); }
            });
        return size;
    };
    CHECK(window_size(false, true).x == 800);
    const ponko::vec2 restored = window_size(true, false);
    CHECK(restored.x == 1024 && restored.y == 768);

    // A sea from a wave spectrum.
    ponko::game("c++ spectrum", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ponko::wave_spectrum spectrum({12, 4}, 2);
        CHECK(spectrum.tile == 256 && spectrum.resolution == 128);
        spectrum.seed = 7;
        const auto sea = ctx.spawn_water(ponko::water_desc::sea(0, {12, 4}, 2).with_spectrum(spectrum));
        float spread = 0;
        for (int i = 0; i < 4; ++i) spread += std::fabs(ctx.water_height(sea, {i * 17.0f, i * -9.0f}, i * 0.7f));
        CHECK(spread > 0.001f);
        CHECK(ctx.water_drawn_time(sea) == static_cast<float>(ctx.sim_time()));
        const ponko::entity dry = ctx.world().spawn();
        throws([&] { ctx.water_drawn_time(dry); });
        spectrum.tile = 0;
        throws_invalid([&] { ctx.spawn_water(ponko::water_desc::sea(0, {12, 4}, 2).with_spectrum(spectrum)); }, "tile");
    });

    // The sun's glint of the water (PonkoWaterDesc version 3).
    ponko::game("c++ glint", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        auto lake = ponko::water_desc::lake({0, 0}, {20, 20}, 0);
        CHECK(lake.glint == 1 && lake.glint_sharpness == 600);
        lake.glint = 0.4f;
        lake.glint_sharpness = 300;
        ctx.spawn_water(lake);
        lake.glint = -1;
        throws_invalid([&] { ctx.spawn_water(lake); }, "glint");
    });

    // Buoyancy from a descriptor: sea water, no ripples, points of its own.
    ponko::game("c++ raft", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        const ponko::entity raft = ctx.world().spawn();
        auto planks = ponko::buoyancy_desc::box({2, 0.4f, 2});
        CHECK(planks.point_count == 8 && planks.water_density == PONKO_FRESH_WATER_DENSITY && planks.ripples);
        planks.water_density = 1025;
        planks.ripples = false;
        ctx.set_buoyancy(raft, planks);
        auto read = ctx.buoyancy(raft);
        CHECK(read && read->water_density == 1025 && !read->ripples && read->point_count == 8);
        auto hull = ponko::buoyancy_desc::from_points({{-1, 0, 0}, {1, 0, 0}, {0, 0, -1}, {0, 0, 1}}, 0.6f, 0.3f);
        CHECK(hull.point_count == 4 && hull.volume == 0.6f && hull.drag == PONKO_BUOYANCY_DRAG);
        ctx.set_buoyancy(raft, hull);
        CHECK(ctx.buoyancy(raft)->point_count == 4);
        throws_invalid([&] { ponko::buoyancy_desc::from_points({}, 1, 1); }, "points must hold");
        hull.water_density = 0;
        throws_invalid([&] { ctx.set_buoyancy(raft, hull); }, "water_density must be positive");
        CHECK(ctx.remove_buoyancy(raft) && !ctx.buoyancy(raft));
    });

    // The navmesh crowd's counts: one step a tick, every agent it moved.
    ponko::nav_crowd_stats crowd_stats{};
    ponko::game("c++ nav crowd", 1, 1).fixed_hz(60)
        .add_builtin(ponko::phase::after_physics, ponko::systems::step_navmesh3d)
        .sim_system([&](ponko::ctx& ctx) { crowd_stats = ctx.navmesh_crowd_stats(); })
        .run_headless(10, [](ponko::ctx& ctx) {
            throws_kind([&] { ctx.navmesh_crowd_stats(); }, PONKO_ERROR_NOT_FOUND);
            ponko::nav_sources sources;
            sources.add_mesh(ponko::mesh_data::plane(20), ponko::transform3d_at({0, 0, 0}));
            ctx.bake_navmesh(sources);
            for (int i = 0; i < 3; ++i) {
                auto e = ctx.world().spawn(ponko::transform3d_at({-5, 0, float(i - 1)}));
                ctx.set_nav_agent(e, 2, 0.25f);
                ctx.set_nav_avoidance(e);
                ctx.set_nav_destination(e, ponko::vec3{5, 0, 0});
            }
        });
    CHECK(crowd_stats.steps == 10 && crowd_stats.agent_steps == 30 && crowd_stats.work > 0);

    // This thread's allocations, and a PONKO_PROFILE_SCOPE counting the ones made inside it.
    // Each block is stored through `alloc_sink`, a volatile pointer: an optimizing build may
    // otherwise remove a new/delete pair nothing else reads, and count nothing (C++14 lets
    // the compiler elide such an allocation; clang does in a Release build).
    [[maybe_unused]] static void* volatile alloc_sink = nullptr;
    ponko::game("c++ allocs", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ctx.set_profiling(true);
        ponko::alloc_counts before{}, after{};
        {
            PONKO_PROFILE_SCOPE("c++/alloc");
            before = ponko::thread_alloc_counts();
            auto* boxed = new int(7); // counted: PONKO_COUNT_CPP_ALLOCATIONS is on in this program
            alloc_sink = boxed;
            after = ponko::thread_alloc_counts();
            delete boxed;
        }
        CHECK(after.count - before.count == 1 && after.bytes - before.bytes == sizeof(int));
        // Net bytes: PONKO_COUNT_CPP_ALLOCATIONS counts the frees too, so what is given back leaves them.
        // This thread's figure: what other threads (the engine's workers, still freeing what an
        // earlier game left) give back meanwhile isn't in it, so the counts are exact.
        {
            const std::int64_t held = ponko::thread_net_alloc_bytes();
            auto* block = new char[4096];
            alloc_sink = block;
            const std::int64_t holding = ponko::thread_net_alloc_bytes();
            delete[] block;
            const std::int64_t released = ponko::thread_net_alloc_bytes();
            CHECK(holding - held == 4096 && released == held);
        }
        ctx.set_profiling(false);
    });

    // The GPU timing choice: the default is auto, and what is set reads back.
    ponko::game("c++ gpu timing", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        CHECK(ctx.gpu_timing() == ponko::gpu_timing_auto());
        // Headless: no GPU, and it says so.
        CHECK(ctx.gpu_untimed() == ponko::gpu_untimed::no_gpu);
        ctx.set_gpu_timing(ponko::gpu_timing_every(4));
        CHECK(ctx.gpu_timing().kind == ponko::gpu_timing_kind::every && ctx.gpu_timing().every == 4);
        ctx.set_gpu_timing(ponko::gpu_timing_off());
        CHECK(ctx.gpu_timing() == ponko::gpu_timing_off());
        ctx.set_gpu_timing(ponko::gpu_timing_auto());
        CHECK(ctx.gpu_timing() == ponko::gpu_timing_auto());
    });

    // A sliced loader: its state is built in pieces and handed over once.
    ponko::game("c++ sliced", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        std::string level(200, '.');
        for (std::size_t i = 0; i < level.size(); i += 4) level[i] = '#';
        ponko::memory_source files("walls");
        files.with("walls.txt", level);
        ctx.add_background_asset_source(files);
        ponko::asset_group group("level");
        group.sliced("walls.txt", [](const std::uint8_t* data, std::size_t len) {
            return round5::walls{std::vector<std::uint8_t>(data, data + len)};
        });
        const auto id = ctx.start_asset_group(std::move(group));
        ctx.finish_uploads();
        CHECK(ctx.asset_group_state(id) == ponko::group_state::ready);
        const auto walls = ctx.take_asset_group_sliced<round5::walls>(id, "walls.txt");
        CHECK(walls && walls->count == 50 && walls->at == 200);
        throws_kind([&] { ctx.take_asset_group_sliced<round5::walls>(id, "walls.txt"); }, PONKO_ERROR_NOT_FOUND);

        ponko::asset_group decoded("one-shot level");
        decoded.decoded("walls.txt", [](const std::uint8_t* data, std::size_t len) {
            return std::string(data, data + len);
        });
        const auto decoded_id = ctx.start_asset_group(std::move(decoded));
        ctx.finish_uploads();
        CHECK(ctx.asset_group_state(decoded_id) == ponko::group_state::ready);
        const auto value = ctx.take_asset_group_decoded<std::string>(decoded_id, "walls.txt");
        CHECK(value && *value == level);
        throws_kind([&] { ctx.take_asset_group_decoded<std::string>(decoded_id, "walls.txt"); },
                    PONKO_ERROR_NOT_FOUND);
    });
}


// Rollback for a whole game (ponko_ctx_rollback_*): two peers, each a headless game on its own
// thread, trade packets that arrive late and out of order. Both end in the world an offline run with
// the same inputs has, with many rollbacks on the way. And world snapshots on their own.
namespace rollback_test {
struct Pad { std::int8_t dx; std::uint8_t fire; };
struct Racer { std::uint32_t id; float x, v; std::uint32_t shots; };
constexpr std::uint32_t delay = 2;
constexpr std::uint64_t active = 60, frames = 120;
Pad pad(std::uint32_t p, std::uint64_t t) {
    if (t >= active) return Pad{0, 0};
    const std::uint64_t h = (t / 3 + 1) * 2654435761u + p * 40503u;
    return Pad{std::int8_t(int(h >> 7 & 3) - 1), std::uint8_t(h >> 11 & 1)};
}
void race(ponko::ctx& ctx, bool online) {
    const std::uint64_t t = ctx.sim_tick();
    Pad pads[2];
    for (std::uint32_t p = 0; p < 2; ++p)
        pads[p] = online ? ctx.rollback_input<Pad>(p) : (t >= delay ? pad(p, t - delay) : Pad{0, 0});
    ctx.world().each([&](Racer& r) {
        r.v = r.v * 0.9f + float(pads[r.id].dx);
        r.x += r.v / 60.0f;
        if (pads[r.id].fire && t % 5 == 0) r.shots++;
    });
}
void setup(ponko::ctx& ctx) {
    for (std::uint32_t id = 0; id < 2; ++id) ctx.world().spawn(Racer{id, float(id) * 10.0f, 0.0f, 0});
}
using State = std::vector<std::uint32_t>;
State state(ponko::world_view w) {
    State out(8, 0);
    w.each([&](const Racer& r) {
        std::memcpy(&out[r.id * 4], &r, sizeof(Racer));
    });
    return out;
}
struct Wire {
    std::mutex lock;
    std::condition_variable turn;
    int waiting = 0;
    std::uint64_t generation = 0;
    struct Packet { std::uint32_t to; std::uint64_t due, seq; std::vector<std::uint8_t> bytes; };
    std::vector<Packet> packets;
    // Both peers meet here once a frame, so their frame clocks agree.
    void meet() {
        std::unique_lock<std::mutex> l(lock);
        const auto mine = generation;
        if (++waiting == 2) { waiting = 0; ++generation; turn.notify_all(); return; }
        CHECK(turn.wait_for(l, std::chrono::seconds(30), [&] { return generation != mine; }));
    }
};
struct Peer { std::uint64_t tick = 0; State last; PonkoRollbackStats stats{}; bool desync = true; };
Peer peer(std::uint32_t me, Wire& wire) {
    Peer result;
    std::uint64_t frame = 0, seq = 0, noise = 17 + me;
    ponko::game("rollback peer", 1, 1)
        .headless_frames(true)
        .sim_system([](ponko::ctx& ctx) { race(ctx, true); }, "race")
        .system([&](ponko::ctx& ctx) {
            const std::uint64_t t = ctx.sim_tick();
            result.tick = t;
            result.last = state(ctx.world());
            ctx.rollback_set_input(pad(me, t));
            auto packet = ctx.rollback_packet();
            noise = noise * 6364136223846793005ull + 1442695040888963407ull;
            {
                std::lock_guard<std::mutex> l(wire.lock);
                // 1 to 5 frames late: later packets often overtake earlier ones.
                wire.packets.push_back({1 - me, frame + 1 + (noise >> 33) % 5, ++seq,
                                        std::vector<std::uint8_t>(packet.first, packet.first + packet.second)});
            }
            wire.meet();
            ++frame;
            std::vector<Wire::Packet> due;
            {
                std::lock_guard<std::mutex> l(wire.lock);
                for (std::size_t i = 0; i < wire.packets.size();) {
                    if (wire.packets[i].to == me && wire.packets[i].due <= frame) {
                        due.push_back(std::move(wire.packets[i]));
                        wire.packets.erase(wire.packets.begin() + std::ptrdiff_t(i));
                    } else {
                        ++i;
                    }
                }
            }
            std::sort(due.begin(), due.end(), [](const Wire::Packet& a, const Wire::Packet& b) { return a.seq > b.seq; });
            for (auto& p : due) CHECK(ctx.rollback_receive(p.bytes.data(), p.bytes.size()));
            result.stats = ctx.rollback_stats();
            result.desync = ctx.rollback_desynced();
        }, "net")
        .run_headless(frames, [&](ponko::ctx& ctx) {
            setup(ctx);
            PonkoRollbackConfig config = ponko::rollback_config(2, me);
            config.input_delay = delay;
            config.checksum_every = 1;
            ctx.rollback_start(config);
            ctx.rollback_set_input(pad(me, 0));
            CHECK(ctx.rollback_frame() == 0);
            (void)ctx.rollback_confirmed_frame();
        });
    return result;
}
}  // namespace rollback_test

static void rollback_two_peers() {
    using namespace rollback_test;
    // Offline: the world at the start of every tick.
    std::vector<State> offline;
    ponko::game("rollback offline", 1, 1)
        .headless_frames(true)
        .sim_system([](ponko::ctx& ctx) { race(ctx, false); }, "race")
        .system([&](ponko::ctx& ctx) { offline.resize(ctx.sim_tick() + 1); offline[ctx.sim_tick()] = state(ctx.world()); }, "record")
        .run_headless(frames + 1, setup);
    Wire wire;
    Peer peers[2];
    std::thread second([&] { peers[1] = peer(1, wire); });
    peers[0] = peer(0, wire);
    second.join();
    for (auto& p : peers) {
        CHECK(!p.desync);
        CHECK(p.stats.rollbacks > 0 && p.stats.resimulated >= p.stats.rollbacks);
        CHECK(p.tick < offline.size() && p.last == offline[p.tick]);
    }
    CHECK(peers[0].tick == peers[1].tick && peers[0].last == peers[1].last);

    // Snapshots on their own: save, change, restore.
    ponko::world w;
    auto a = w.spawn(Racer{0, 1.0f, 0.0f, 0});
    ponko::world_snapshot snapshot;
    w.save_snapshot(snapshot);
    CHECK(snapshot.size() == 1);
    w.set(a, Racer{0, 5.0f, 0.0f, 0});
    auto b = w.spawn(Racer{1, 2.0f, 0.0f, 0});
    w.restore_snapshot(snapshot);
    CHECK(w.get<Racer>(a).x == 1.0f && !w.alive(b));
    CHECK(w.spawn(Racer{1, 2.0f, 0.0f, 0}) == b);
    ponko::world other;
    throws([&] { other.restore_snapshot(snapshot); });
}

// Steam's store-side services before steam::start: every call does nothing.
static void steam_services_without_steam() {
    CHECK(!ponko::steam::running());
    ponko::steam::update();
    CHECK(!ponko::steam::unlock_achievement("FIRST_WIN") && !ponko::steam::achievement("FIRST_WIN"));
    CHECK(!ponko::steam::set_stat("wins", std::int32_t{1}) && !ponko::steam::stat_i32("wins"));
    CHECK(!ponko::steam::set_stat("distance", 1.5f) && !ponko::steam::stat_f32("distance"));
    CHECK(!ponko::steam::store_stats() && !ponko::steam::set_rich_presence("status", "Menu"));
    ponko::steam::clear_rich_presence();
    CHECK(!ponko::steam::overlay_open() && !ponko::steam::is_steam_deck() && !ponko::steam::is_big_picture());
    CHECK(!ponko::steam::show_text_input(ponko::steam::text_mode::single_line, "Name", "", 16));
    CHECK(ponko::steam::take_text_input().first == PONKO_STEAM_TEXT_NONE);
    CHECK(!ponko::steam::show_floating_keyboard(ponko::steam::text_mode::numeric, 0, 0, 200, 30));
    CHECK(!ponko::steam::cloud_enabled());
    const ponko::steam::leaderboard daily("daily", ponko::steam::score_order::fastest);
    CHECK(!daily.submit(61500, {1, 2}) && !daily.submit(61500) && !daily.take_result());
    daily.refresh();
    CHECK(!daily.top(10) && !daily.around_me(5) && !daily.friends());
}

static void joystick_inputs_and_effects() {
    ponko::game("joystick", 1, 1).run_headless(0, [](ponko::ctx& ctx) {
        ponko::action_map map;
        ponko::joystick_binding binding;
        CHECK(binding.struct_size == sizeof(PonkoJoystickBinding) && binding.version == PONKO_JOYSTICK_BINDING_VERSION);
        CHECK(binding.saturation == 1.0f && binding.deadzone == 0.0f);
        binding.source = PONKO_JOYSTICK_BIND_AXIS;
        binding.range = PONKO_JOYSTICK_AXIS_UNIPOLAR;
        binding.saturation = 1.0f;
        map.add_joystick_binding("pedal", binding);
        ctx.set_actions(map);
        CHECK(ponko_ctx_feed_input(ctx.raw(), 9, 0, 0, 0) == PONKO_OK);
        CHECK(ponko_ctx_feed_input(ctx.raw(), 11, 0, 0, -0.5f) == PONKO_OK);
        CHECK(ponko_ctx_feed_input(ctx.raw(), 12, 0, 19, 1) == PONKO_OK);
        CHECK(ponko_ctx_feed_input(ctx.raw(), 13, 0, 0, 3) == PONKO_OK);
        CHECK(ctx.joystick_info(0).connected);
        CHECK(ctx.joystick_name(0).empty());
        CHECK(ctx.joystick_axis(0, 0) == -0.5f);
        CHECK(ctx.action_axis("pedal") == 0.25f);
        CHECK(ctx.joystick_button(0, 19).pressed);
        CHECK(ctx.joystick_hat(0, 0).y == -1);
        ponko::force_feedback force;
        force.spring = 0.1f;
        ctx.set_force_feedback(0, force);
        ctx.set_force_feedback(0, ponko::force_feedback{});
        // A request whose header nobody set is refused.
        PonkoForceFeedback unset{};
        throws([&] { ctx.set_force_feedback(0, unset); });
        auto newer = ponko::joystick_binding{};
        newer.version = PONKO_JOYSTICK_BINDING_VERSION + 1;
        throws([&] { map.add_joystick_binding("pedal", newer); });
    });
}

int main() {
    rollback_two_peers();
    steam_services_without_steam();
    hdr_output();
    controllers();
    joystick_inputs_and_effects();
    key_labels();
    required_components();
    game_states();
    what_belongs_to_a_state();
    draw_space_names_the_coordinates();
    localization();
    viewports();
    sprite_flips();
    state_huds();
    levels_and_tilemaps();
    gltf_scenes();
    scene_lighting();
    model_lights_and_cameras();
    quality_autotune();
    newest_look_fields();
    rich_text();
    pinned_layouts();
    lists_in_rows();
    actions_in_rich_text();
    terrain_files();
    abi_version_is_checked();
    declared_access();
    command_barriers();
    command_spawn_ids();
    worlds();
    names_and_reflection();
    resources();
    edits();
    colors_and_vectors();
    saves_as_json();
    data_files();
    described_schemas_reach_capabilities();
    scenes_and_prefabs();
    project_file_test();
    mods();
    code_mods();
    world_text();
    world_text2d();
    three_d();
    skeletons();
    crowds();
    skeletons2d();
    lod_groups();
    morph_targets();
    sound3d();
    animators();
    animator_layers_and_blend_trees();
    headless_wrapper_calls();
    safe_area();
    shader_files();
    inverse_kinematics();
    streaming();
    streamed_worlds();
    terrain_rebuild();
    model_material_overrides();
    handle_lifecycle();
    asset_streaming();
    native_control_method();
    parallel_queries();
    change_detection();
    presence_filters();
    query_cache_hints();
    wide_queries();
    presence_filters_allocate_nothing();
    games();
    attachments();
    attachments3d();
    hierarchy();
    hierarchy_commands();
    physics();
    physics_queries2d();
    collision_layers();
    physics_queries3d();
    physics_queries3d_inside_loops();
    joints3d();
    vehicles();
    phases();
    plugins_setups_and_system_ids();
    lockstep();
    messages();
    lobby_client();
    replication();
    navigation();
    navigation_carving();
    navigation_links();
    group_orders();
    fog_of_war();
    navigation_save_load();
    particles3d();
    particles2d();
    effects();
    ragdolls();
    contacts3d();
    ribbons_and_decals();
    retained_ui();
    retained_ui_presets();
    retained_ui_still_screen_costs_no_layout();
    retained_ui_access();
    ui_panels();
    events();
    profiling();
    rng_matches_rust();
    grid_views_match_engine_queries();
    native_coverage();
    wrapper_coverage();
    headless_frames_ui();
    remaining_bindings();
    focus_huds_and_collision_files();
    ime_composition();
    touch_input();
    presses_and_carets();
    levels_that_begin();
    versioned_descriptors_retargeting_and_prediction();
    versioned_render_descriptors();
    camera_rigs();
    headless_play();
    behavior_trees();
    world_brains();
    world_brains_in_loops();
    native_parity_round5();
    brain_rows_in_typed_loops();
    lossy_loopback_links();
    brain_values_ripples_and_ui_area();
    std::cout << "C++ wrapper tests passed\n";
}
