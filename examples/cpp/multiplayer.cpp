// Playing with somebody in a browser: one program that hosts on the desktop
// and joins from a web page (the guide's "Multiplayer in the browser"). Three
// ways, picked with play=...:
//
//   lockstep    every machine runs the same game from the same inputs
//   replicate   the desktop is the server, the page a client of its world
//   lobby       both meet in a lobby room and connect peer to peer (WebRTC)
//
// On the desktop it hosts, without a window, and prints what to join:
//
//   ponko_cpp_multiplayer play=lockstep
//   ponko_cpp_multiplayer play=lobby lobby=127.0.0.1:7700
//
// As a web build (web/build-cpp.sh --features webrtc) it joins what the
// page's address names, which is what a web game's main gets as arguments:
//
//   http://localhost:8000/?play=lockstep&server=ws://127.0.0.1:7778
//   http://localhost:8000/?play=lobby&lobby=ws://127.0.0.1:7701&room=KQ7X2M
//
// web/smoke/cpp-multiplayer.mjs plays all three with a headless browser.
#include "ponko.hpp"

#include <chrono>
#include <cstdint>
#include <cstdio>
#include <stdexcept>
#include <string>
#include <thread>

#ifdef __wasm__
constexpr bool in_page = true;
#else
constexpr bool in_page = false;
#endif

/// The value of the argument `name=value`, or "".
static std::string argument(int argc, char** argv, const std::string& name) {
    for (int i = 1; i < argc; ++i) {
        const std::string a = argv[i];
        if (a.compare(0, name.size() + 1, name + "=") == 0) return a.substr(name.size() + 1);
    }
    return {};
}

/// In a page, frame by frame; on the desktop without a window, until a system
/// quits or a minute passed.
template<class Setup> static void run(ponko::game& game, Setup setup) {
#ifdef __wasm__
    game.run(setup);
#else
    game.sim_system([](ponko::ctx&) { std::this_thread::sleep_for(std::chrono::milliseconds(8)); }, "a real clock");
    game.run_headless(7500, setup);
#endif
}

static void say(const std::string& line) {
    std::printf("%s\n", line.c_str());
    std::fflush(stdout);
}

/// What one player does in one tick.
struct Pad {
    std::uint32_t pressed;
};

static void lockstep(const std::string& server) {
    struct Seen {
        std::uint64_t sum = 0;
        std::uint32_t others = 0;
    } seen;
    std::string udp_error;
    ponko::game game("Lockstep", 640, 360);
    if (in_page) {
        // A page has no UDP: that call says what to use.
        try {
            ponko::game("Lockstep", 1, 1).lockstep_join("127.0.0.1:7777");
        } catch (const ponko::error& e) { udp_error = e.what(); }
        game.lockstep_join_web(server.c_str());
    } else {
        // ANCHOR: lockstep_web
        // UDP for desktop players, WebSocket for players in a browser, who
        // join with game.lockstep_join_web("ws://192.168.1.20:7778").
        std::uint16_t port = 0;
        game.lockstep_host("0.0.0.0:0", 2).lockstep_accept_web("0.0.0.0:0", &port);
        // ANCHOR_END: lockstep_web
        say("hosting ws://127.0.0.1:" + std::to_string(port));
    }
    game.sim_system([&](ponko::ctx& ctx) {
        const std::uint32_t tick = std::uint32_t(ctx.sim_tick());
        for (std::uint32_t p = 0; p < ctx.players(); ++p)
            if (auto pad = ctx.input<Pad>(p)) {
                seen.sum = seen.sum * 31 + pad->pressed * (p + 1);
                if (p != ctx.player() && pad->pressed) ++seen.others;
            }
        ctx.set_input(Pad{(tick * 7 + ctx.player()) % 5});
        if (tick == 240)
            say("{\"player\":" + std::to_string(ctx.player()) + ",\"players\":" + std::to_string(ctx.players()) +
                ",\"sum\":\"" + std::to_string(seen.sum) + "\",\"others\":" + std::to_string(seen.others) +
                ",\"desync\":" + (ctx.desynced() ? "true" : "false") + ",\"udpError\":\"" + udp_error + "\"}");
    }, "play");
    run(game, [](ponko::ctx&) {});
}

/// What the server moves and every client sees.
struct Crab {
    float x;
    std::uint32_t steps;
};

static void replicate(const std::string& server) {
    ponko::game game("Replication", 640, 360);
    if (in_page) {
        game.messages(ponko::net_messages::join_web(server.c_str()));
    } else {
        // ANCHOR: replicate_web
        auto net = ponko::net_messages::host("0.0.0.0:0", 16);
        const std::uint16_t port = net.accept_web("0.0.0.0:0"); // 0: any free one
        game.messages(std::move(net));
        // A page joins with ponko::net_messages::join_web("ws://192.168.1.20:7778").
        // ANCHOR_END: replicate_web
        say("hosting ws://127.0.0.1:" + std::to_string(port));
    }
    std::uint16_t seen_it = 0;
    bool said = false;
    game.sim_system([&](ponko::ctx& ctx) {
        if (in_page) {
            Crab seen{};
            ctx.world().each([&](const Crab& crab) { seen = crab; });
            if (said || seen.steps < 60) return;
            said = true;
            ctx.replication_send(PONKO_EVENT_TO_SERVER, seen_it, seen);
            say("{\"steps\":" + std::to_string(seen.steps) + ",\"x\":" + std::to_string(seen.x) + "}");
            return;
        }
        if (!ctx.replication_clients().empty())
            ctx.world().each([](Crab& crab) { crab.x = float(++crab.steps) * 0.5f; });
        for (const auto& event : ctx.net_events())
            if (event.kind == seen_it) say("{\"heard\":true}");
    }, "play");
    run(game, [&](ponko::ctx& ctx) {
        const std::vector<PonkoReplicatedField> fields = {
            {"x", offsetof(Crab, x), PONKO_REPLICATED_F32, PONKO_FIELD_EXACT, 0, 0, 0, 0},
            {"steps", offsetof(Crab, steps), PONKO_REPLICATED_U32, PONKO_FIELD_EXACT, 0, 0, 0, 0},
        };
        const auto crab = ctx.replicated<Crab>("Crab", fields);
        ctx.replication(&crab, 1);
        seen_it = ctx.replication_event("SeenIt");
        if (!in_page) ctx.replicate(ctx.world().spawn(Crab{0, 0}));
    });
}

static void meet(const std::string& address, const std::string& code) {
    // ANCHOR: lobby_web
    // The lobby server's WebSocket port from a page, its UDP port otherwise.
    ponko::lobby lobby = in_page ? ponko::lobby::join_web(address.c_str()) : ponko::lobby::join(address.c_str());
    // ANCHOR_END: lobby_web
    std::optional<ponko::net_messages> peer;
    bool asked = false;
    ponko::game game("Lobby", 640, 360);
    game.sim_system([&](ponko::ctx&) {
        lobby.poll();
        while (auto e = lobby.next_event())
            if (e->kind == PONKO_LOBBY_DISCONNECTED || e->kind == PONKO_LOBBY_REFUSED) say("lobby: refused or gone");
        const auto state = lobby.state();
        if (state.connected && !asked) {
            asked = true;
            if (in_page) lobby.join_room(code.c_str());
            else lobby.create_room(4);
        }
        if (state.in_room && !peer) {
            peer = state.is_host ? lobby.rtc_host(4) : lobby.rtc_join(state.host);
            if (state.is_host) say("room " + std::string(state.code));
        }
        if (!peer) return;
        peer->poll();
        while (auto e = peer->next_event()) {
            const std::string text(e->bytes.begin(), e->bytes.end());
            if (e->kind == PONKO_MESSAGE_CONNECTED && in_page)
                peer->send(e->peer, PONKO_LANE_RELIABLE, std::string("hello from the page"));
            if (e->kind == PONKO_MESSAGE) {
                if (!in_page) peer->send(e->peer, PONKO_LANE_RELIABLE, std::string("hello from the desktop"));
                say("{\"said\":\"" + text + "\",\"member\":" + std::to_string(peer->rtc_peer(e->peer)) + "}");
            }
        }
    }, "meet");
    run(game, [](ponko::ctx&) {});
}

int main(int argc, char** argv) {
    try {
        const std::string play = argument(argc, argv, "play");
        if (play == "lockstep") lockstep(argument(argc, argv, "server"));
        else if (play == "replicate") replicate(argument(argc, argv, "server"));
        else if (play == "lobby") meet(argument(argc, argv, "lobby"), argument(argc, argv, "room"));
        else if (play == "throw") {
            // What a player reads when a system throws in a page.
            ponko::game game("Throws", 640, 360);
            run(game.sim_system([](ponko::ctx&) { throw std::runtime_error("no such crab"); }), [](ponko::ctx&) {});
        } else {
            std::fprintf(stderr, "play=lockstep, play=replicate or play=lobby\n");
            return 2;
        }
    } catch (const ponko::error& e) {
        std::fprintf(stderr, "error: %s\n", e.what());
        return 1;
    }
    return 0;
}
