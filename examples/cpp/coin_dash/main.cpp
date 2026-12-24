// Coin Dash in C++: a small, complete game on ponko.hpp, the port of the
// Rust reference game examples/coin_dash. A title screen, settings (UI scale,
// volume, rebindable controls, language), rounds (collect every coin before
// the clock runs out), a pause, a result screen and a saved best time, in
// English and Arabic. The rules are in game.hpp, which scenarios.cpp drives
// without a window through the engine's input scenarios.
//
//   ./ponko_cpp_coin_dash                                   play (a window)
//   ./ponko_cpp_coin_dash --smoke headless [--report r.json]  no window, no GPU
//   ./ponko_cpp_coin_dash --smoke window [--report r.json]    a real window
//
// Move: arrow keys, WASD or the left stick. Enter / Space / South: start,
// resume, play again. R / West: restart the round. Esc / P / Start: pause
// (quit on the title screen). Q / East: back to the title. O / North: settings.
//
// The smoke modes play the game by themselves, from the title screen through
// the settings and a won round and back, and print (or write) a JSON report
// of what they saw; they exit with 0 when the walk-through finished. The
// best time, most coins and the settings are saved in the player's data
// folder (PONKO_DATA_DIR moves it).
#include "game.hpp"

#include <cstring>
#include <fstream>
#include <iostream>
#include <memory>

using namespace coin_dash;

namespace {

/// Ticks to stay on a screen before moving on, so each is shown for a few frames.
constexpr std::uint64_t DWELL = 20;
/// The walk-through gives up after this many ticks (ten rounds' worth of time).
constexpr std::uint64_t MAX_TICKS = 10 * std::uint64_t(ROUND_SECONDS) * 60;

enum class Step { open_settings, close_settings, start, play, leave, done };

/// What the walk-through saw: the report, as JSON. A resource.
struct Report {
    char mode[16] = "";
    /// The screens it was on, in order.
    char screens[256] = "";
    std::uint32_t rounds_played = 0, rounds_won = 0;
    /// The best time in seconds, 0 without a won round.
    float best_time = 0;
    char progress_at_start[16] = "", settings_at_start[16] = "", storage_dir[1024] = "";
    std::uint32_t coin_width = 0, coin_height = 0;
    std::uint64_t frames = 0, ticks = 0;
    bool finished = false;
};

/// Where the walk-through is.
struct Smoke {
    std::string report_path, screens;
    Step step = Step::open_settings;
    std::uint64_t since = 0;
    /// The screen of the last tick.
    std::string on;
    bool finished = false;
};

const char* name_of(ponko::stored s) {
    return s == ponko::stored::missing ? "missing" : s == ponko::stored::loaded ? "loaded" : "recovered";
}

void finish(ponko::ctx& c, Smoke& smoke, std::uint64_t tick, bool completed) {
    const auto progress = c.resource<Progress>();
    c.edit<Report>([&](Report& r) {
        ponko::set_text(r.screens, smoke.screens);
        r.rounds_played = progress.rounds_played;
        r.rounds_won = progress.rounds_won;
        r.best_time = progress.has_best_time ? progress.best_time : 0;
        r.ticks = tick;
        r.finished = completed;
    });
    smoke.finished = completed;
    const std::string report = c.world().resource_json<Report>() + "\n";
    if (smoke.report_path.empty()) {
        std::cout << report;
    } else if (!(std::ofstream(smoke.report_path) << report)) {
        std::cerr << "coin_dash: could not write the report " << smoke.report_path << "\n";
    }
    c.quit();
}

/// Sim system (runs before rules): the player of the walk-through.
void autoplay(ponko::ctx& c, Smoke& smoke) {
    const std::uint64_t tick = c.sim_tick();
    const Screen on = screen(c);
    if (smoke.on != screen_name(on)) {
        smoke.on = screen_name(on);
        smoke.screens += (smoke.screens.empty() ? "" : ", ") + smoke.on;
    }
    const bool waited = tick - smoke.since >= DWELL;
    Step next = smoke.step;
    switch (smoke.step) {
    case Step::open_settings:
        if (on == Screen::title && waited) { press(c, PONKO_KEY_O); next = Step::close_settings; }
        break;
    case Step::close_settings:
        if (on == Screen::settings && waited) { c.send(CloseSettings{}); next = Step::start; }
        break;
    case Step::start:
        if (on == Screen::title && waited) { press(c, PONKO_KEY_ENTER); next = Step::play; }
        break;
    case Step::play:
        if (on == Screen::playing) chase_nearest_coin(c);
        else if (is_result(on)) next = Step::leave;
        break;
    case Step::leave:
        if (waited) { press(c, PONKO_KEY_Q); next = Step::done; }
        break;
    case Step::done:
        if (on == Screen::title) finish(c, smoke, tick, true);
        break;
    }
    if (tick >= MAX_TICKS) finish(c, smoke, tick, false);
    if (next != smoke.step) {
        smoke.step = next;
        smoke.since = tick;
    }
}

int smoke(const std::string& mode, const std::string& report_path) {
    auto state = std::make_shared<Smoke>();
    state->report_path = report_path;
    ponko::game g(TITLE, std::uint32_t(ARENA.x), std::uint32_t(ARENA.y));
    g.seed(SEED).app_id(APP_ID).sim_system([state](ponko::ctx& c) { autoplay(c, *state); }, "coin_dash::autoplay");
    g.plugin(CoinDash{}).system([](ponko::ctx& c) { c.edit<Report>([](Report& r) { r.frames += 1; }); }, "coin_dash::count_frames");
    auto setup = [mode](ponko::ctx& c) {
        c.world().reflect_resource<Report>(
            {ponko::field("mode", &Report::mode), ponko::field("screens", &Report::screens),
             ponko::field("rounds_played", &Report::rounds_played), ponko::field("rounds_won", &Report::rounds_won),
             ponko::field("best_time", &Report::best_time), ponko::field("progress_at_start", &Report::progress_at_start),
             ponko::field("settings_at_start", &Report::settings_at_start), ponko::field("storage_dir", &Report::storage_dir),
             ponko::field("coin_width", &Report::coin_width), ponko::field("coin_height", &Report::coin_height),
             ponko::field("frames", &Report::frames), ponko::field("ticks", &Report::ticks), ponko::field("finished", &Report::finished)});
        Report report;
        ponko::set_text(report.mode, mode);
        ponko::set_text(report.progress_at_start, name_of(c.resource<SaveFile>().load));
        ponko::set_text(report.settings_at_start, name_of(c.resource<SettingsFile>().load));
        ponko::set_text(report.storage_dir, c.storage_dir());
        const Art art = c.resource<Art>();
        report.coin_width = art.coin.width;
        report.coin_height = art.coin.height;
        c.set_resource(report);
    };
    if (mode == "window") {
        g.run(setup);
    } else {
        g.run_headless(MAX_TICKS + 1, setup);
    }
    if (!state->finished) {
        std::cerr << "coin_dash: the walk-through did not finish\n";
        return 1;
    }
    return 0;
}

int usage() {
    std::cerr << "usage: ponko_cpp_coin_dash [--smoke headless|window [--report <file>]]\n";
    return 2;
}

}  // namespace

int main(int argc, char** argv) {
    try {
        if (argc == 1) {
            ponko::game g(TITLE, std::uint32_t(ARENA.x), std::uint32_t(ARENA.y));
            build(g).run();
            return 0;
        }
        if (std::strcmp(argv[1], "--smoke") != 0 || argc < 3) return usage();
        const std::string mode = argv[2];
        if (mode != "headless" && mode != "window") return usage();
        std::string report;
        if (argc == 5 && std::strcmp(argv[3], "--report") == 0) report = argv[4];
        else if (argc != 3) return usage();
        return smoke(mode, report);
    } catch (const std::exception& e) {
        std::cerr << "coin_dash: " << e.what() << "\n";
        return 1;
    }
}
