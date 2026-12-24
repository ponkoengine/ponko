// Coin Dash in C++: the reference game of examples/coin_dash (Rust), written
// against ponko.hpp with the same rules, screens, controls, settings, saving
// and sounds. Shared by main.cpp (the program) and scenarios.cpp (its tests).
//
// Three layers, each a plugin and testable on its own, as in the Rust game:
//
// 1. PlayerInput: the named actions with their keys, gamepad buttons and
//    on-screen controls.
// 2. Rules: rules (sim system) is the whole game. It reads only the actions
//    and the world, so a test that presses the same keys gets the same result.
// 3. Drawing: the engine's built-in sprite system draws the entities; hud
//    adds the text. Neither changes the game.
//
// SettingsScreen is a fourth plugin beside them (the retained UI's settings
// screen with rebinding), and CoinDash adds all four.
//
// The game moves through the engine's game states: title -> playing <->
// paused (pushed over it), playing -> result -> playing again (or back to the
// title), and title <-> settings. Every resource is a plain struct, so tools
// see the same state as the systems; Round and Progress are reflected.
//
// Where the C++ port differs from the Rust one, and why:
// - The chosen keys and buttons are saved in their own file, controls.json, in
//   the engine's action-map format (action_map::to_json), next to
//   settings.json. Rust keeps them inside settings.json, by Rust enum names.
// - Keys are shown by the engine's key labels (ctx::key_label, "Esc" for
//   Escape), which follow the keyboard layout; Rust prints its enum names.
// - Its files go in their own folder (APP_ID "coin-dash-cpp"), so the two
//   builds never read each other's settings.
// - The C library is built with text shaping, so Arabic is always offered.
#pragma once
#include "ponko.hpp"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <optional>
#include <string>
#include <vector>

namespace coin_dash {

using ponko::vec2;
namespace ui = ponko::ui;

/// Size of the playfield, in world units (the window starts the same size).
constexpr vec2 ARENA{800.0f, 600.0f};
/// Coins on the field at the start of a round.
constexpr std::uint32_t COINS = 8;
/// Seconds to collect them all.
constexpr float ROUND_SECONDS = 20.0f;
/// Player speed, units per second.
constexpr float SPEED = 240.0f;
constexpr float PLAYER_RADIUS = 14.0f;
constexpr float COIN_RADIUS = 10.0f;
/// Random seed for coin layouts: the same seed and inputs always give the same game.
constexpr std::uint64_t SEED = 2024;
/// The folder in the player's data folder where the files are kept.
constexpr const char* APP_ID = "coin-dash-cpp";
/// The coin's file, relative to assets/.
constexpr const char* COIN_ASSET = "coin_dash/coin.png";
/// The pause menu: its texts, its buttons and where they are. rules asks what the player did in it.
constexpr const char* PAUSE_MENU = "coin_dash/ui/pause.json";
/// The string tables, English (the reference) first.
constexpr std::array<const char*, 2> LANGUAGES{"coin_dash/lang/cpp/en.json", "coin_dash/lang/cpp/ar.json"};

/// The player. Position is the entity's transform2d.
struct Player {};
/// A coin to collect.
struct Coin {};

/// The pictures: a procedural disc (the player) and the coin, the one file the game loads.
struct Art {
    ponko::texture disc;
    ponko::texture coin;
};

/// The sound effects, made from sine tones at startup (no sound files).
struct Sounds {
    ponko::sound pickup, win, lose, select;
};

/// Which screen the game is on: the game's state.
enum class Screen : std::uint32_t { title, settings, playing, paused, result_won, result_lost };

inline bool is_result(Screen s) { return s == Screen::result_won || s == Screen::result_lost; }

inline const char* screen_name(Screen s) {
    switch (s) {
    case Screen::title: return "Title";
    case Screen::settings: return "Settings";
    case Screen::playing: return "Playing";
    case Screen::paused: return "Paused";
    case Screen::result_won: return "Result(Won)";
    case Screen::result_lost: return "Result(Lost)";
    }
    return "?";
}

/// Round bookkeeping. One resource, so tests and tools can read it directly.
struct Round {
    std::uint32_t collected = 0;
    float time_left = ROUND_SECONDS;
    /// 0 before the first round, then 1 for the first round, +1 for every new one.
    std::uint32_t number = 0;
    /// The finished round beat a saved best (set when it ends).
    bool new_best = false;
};

/// An event: the player is done with the settings screen (its Back button or
/// the Escape key).
struct CloseSettings {};

/// The action names, resolved once at startup: queries by id are an array index.
struct Act {
    ponko::action_id movement, confirm, restart, pause, back, settings;
};

inline Screen screen(ponko::ctx& c) { return c.state<Screen>(); }

// ---- Saved files --------------------------------------------------------------

/// Layout version of the progress file; another version is recovered from.
constexpr std::uint32_t SAVE_VERSION = 1;
/// The progress file's name in the game's storage.
constexpr const char* PROGRESS_FILE = "progress.json";

/// How a round ended.
enum class Outcome { won, lost };

/// What survives between runs: the best results over all rounds.
struct Progress {
    std::uint32_t version = 0;
    /// Fastest win, in seconds into the round (when has_best_time).
    float best_time = 0;
    bool has_best_time = false;
    /// Most coins in one round, won or not (the high score).
    std::uint32_t best_coins = 0;
    std::uint32_t rounds_played = 0;
    std::uint32_t rounds_won = 0;

    /// Whether the numbers could have come from this game.
    bool is_valid() const {
        return version == SAVE_VERSION && best_coins <= COINS && rounds_won <= rounds_played &&
               (!has_best_time || (std::isfinite(best_time) && best_time > 0 && best_time <= ROUND_SECONDS));
    }

    /// Counts a finished round; true when it set a new best time or high score.
    bool record(Outcome outcome, std::uint32_t collected, float elapsed) {
        version = SAVE_VERSION;
        rounds_played += 1;
        bool new_best = collected > best_coins;
        best_coins = std::max(best_coins, collected);
        if (outcome == Outcome::won) {
            rounds_won += 1;
            // A win can't take longer than the round or no time at all.
            elapsed = std::clamp(elapsed, 1.1920929e-7f, ROUND_SECONDS);
            if (!has_best_time || elapsed < best_time) {
                best_time = elapsed;
                has_best_time = true;
                new_best = true;
            }
        }
        return new_best;
    }

    /// Puts PROGRESS_FILE into the world's Progress. A missing file is a first run; a file that can't be read, or
    /// holds impossible numbers, is kept as progress.json.bad, and the game starts from zero.
    static ponko::stored load(ponko::ctx& c) {
        return c.storage_load<Progress>(PROGRESS_FILE, [](const Progress& p) { return p.is_valid(); });
    }

    /// Writes PROGRESS_FILE. The engine writes safely: a crash in the middle
    /// leaves the old file, not half a new one.
    static void save(ponko::ctx& c) { c.storage_write_json<Progress>(PROGRESS_FILE); }
};

/// What happened to the progress file. A resource.
struct SaveFile {
    ponko::stored load = ponko::stored::missing;
    /// The last attempt to write failed (a read-only disk, say). The game goes on.
    bool save_failed = false;
};

// ---- Controls -------------------------------------------------------------------

/// Something the player can do, for which a key (and a pad button) can be chosen.
enum class Control : std::uint32_t { move_up, move_down, move_left, move_right, confirm, restart, pause, back, settings };
constexpr std::array<Control, 9> ALL_CONTROLS{Control::move_up, Control::move_down, Control::move_left,
                                              Control::move_right, Control::confirm, Control::restart,
                                              Control::pause, Control::back, Control::settings};

/// The string table key of a control's name on the settings screen.
inline const char* control_key(Control c) {
    static const char* const keys[] = {"control.move_up", "control.move_down", "control.move_left", "control.move_right",
                                       "control.confirm", "control.restart", "control.pause", "control.back",
                                       "control.settings"};
    return keys[std::size_t(c)];
}
/// The action a control's key and button feed: every movement key is one
/// source of "move", so movement has none of its own.
inline const char* control_action(Control c) {
    static const char* const actions[] = {nullptr, nullptr, nullptr, nullptr, "confirm", "restart", "pause", "back", "settings"};
    return actions[std::size_t(c)];
}
/// Movement is the keys here and the left stick on the pad; the stick is not rebindable.
inline bool is_movement(Control c) { return control_action(c) == nullptr; }

/// Keys that always work next to the chosen ones (arrows for movement, Space
/// to confirm, P to pause). They can't be given to another control.
constexpr std::array<ponko::key, 6> FIXED_KEYS{PONKO_KEY_LEFT, PONKO_KEY_RIGHT, PONKO_KEY_UP,
                                               PONKO_KEY_DOWN, PONKO_KEY_SPACE, PONKO_KEY_P};
inline bool is_fixed(ponko::key k) { return std::find(FIXED_KEYS.begin(), FIXED_KEYS.end(), k) != FIXED_KEYS.end(); }

/// The gamepad buttons the retained UI uses for navigation, which no control may take.
inline bool is_reserved_pad(ponko::gamepad_button b) {
    return b == PONKO_GAMEPAD_EAST || b == PONKO_GAMEPAD_DPAD_UP || b == PONKO_GAMEPAD_DPAD_DOWN ||
           b == PONKO_GAMEPAD_DPAD_LEFT || b == PONKO_GAMEPAD_DPAD_RIGHT;
}

/// No gamepad button.
constexpr std::int32_t NO_PAD = -1;

/// Why a key or button was not accepted.
enum class Refusal { none, reserved, fixed, in_use, no_button };
struct Refused {
    Refusal why = Refusal::none;
    /// The control that has it (in_use).
    Control other = Control::move_up;
};

/// The key, and gamepad button, chosen for each Control (in ALL_CONTROLS
/// order). The installed action map is the live record; from_bindings reads
/// this back from it.
struct Controls {
    ponko::key keys[9] = {PONKO_KEY_W, PONKO_KEY_S, PONKO_KEY_A, PONKO_KEY_D, PONKO_KEY_ENTER,
                          PONKO_KEY_R, PONKO_KEY_ESCAPE, PONKO_KEY_Q, PONKO_KEY_O};
    std::int32_t pads[9] = {NO_PAD, NO_PAD, NO_PAD, NO_PAD, PONKO_GAMEPAD_SOUTH,
                            PONKO_GAMEPAD_WEST, PONKO_GAMEPAD_START, PONKO_GAMEPAD_EAST, PONKO_GAMEPAD_NORTH};

    ponko::key key(Control c) const { return keys[std::size_t(c)]; }
    std::optional<ponko::gamepad_button> pad(Control c) const {
        const auto p = pads[std::size_t(c)];
        return p == NO_PAD ? std::nullopt : std::optional<ponko::gamepad_button>(ponko::gamepad_button(p));
    }

    /// Reads the chosen keys and buttons back from bindings made by
    /// bindings_for (the installed ones are ctx::actions()). A control the map
    /// doesn't bind keeps its default.
    static Controls from_bindings(const ponko::action_map& map) {
        Controls controls;
        if (auto move = map.get("move"); move && !move->bindings.empty() && move->bindings[0].kind == PONKO_ACTION_KEYS2) {
            const auto& k = move->bindings[0];
            controls.keys[std::size_t(Control::move_left)] = ponko::key(k.first);
            controls.keys[std::size_t(Control::move_right)] = ponko::key(k.second);
            controls.keys[std::size_t(Control::move_up)] = ponko::key(k.third);
            controls.keys[std::size_t(Control::move_down)] = ponko::key(k.fourth);
        }
        for (Control control : ALL_CONTROLS) {
            const char* name = control_action(control);
            if (!name) continue;
            auto action = map.get(name);
            if (!action) continue;
            // The chosen key comes first, then the chosen button (if any), then the fixed alternate key.
            const auto& sources = action->bindings;
            if (!sources.empty() && sources[0].kind == PONKO_ACTION_KEY)
                controls.keys[std::size_t(control)] = ponko::key(sources[0].first);
            controls.pads[std::size_t(control)] = NO_PAD;
            for (const auto& b : sources)
                if (b.kind == PONKO_ACTION_GAMEPAD_BUTTON) { controls.pads[std::size_t(control)] = std::int32_t(b.first); break; }
        }
        return controls;
    }

    /// Gives `control` the key, unless the key is not allowed. Nothing changes on refusal.
    Refused set_key(Control control, ponko::key k) {
        if (k == PONKO_KEY_ESCAPE || k == PONKO_KEY_TAB) return {Refusal::reserved};
        if (is_fixed(k)) return {Refusal::fixed};
        for (Control other : ALL_CONTROLS)
            if (other != control && key(other) == k) return {Refusal::in_use, other};
        keys[std::size_t(control)] = k;
        return {};
    }

    /// Gives `control` the gamepad button, unless it is not allowed.
    Refused set_pad(Control control, ponko::gamepad_button b) {
        if (is_movement(control)) return {Refusal::no_button};
        if (is_reserved_pad(b)) return {Refusal::reserved};
        for (Control other : ALL_CONTROLS)
            if (other != control && pad(other) == b) return {Refusal::in_use, other};
        pads[std::size_t(control)] = std::int32_t(b);
        return {};
    }

    /// Whether a settings file could have been written by this game: no key or
    /// button twice, no reserved or fixed key, no button on a movement.
    bool is_valid() const {
        std::vector<ponko::key> seen_keys;
        std::vector<std::int32_t> seen_pads;
        for (Control c : ALL_CONTROLS) {
            const ponko::key k = key(c);
            const bool key_ok = !is_fixed(k) && k != PONKO_KEY_TAB && (k != PONKO_KEY_ESCAPE || c == Control::pause) &&
                                std::find(seen_keys.begin(), seen_keys.end(), k) == seen_keys.end();
            seen_keys.push_back(k);
            bool pad_ok = true;
            if (auto b = pad(c)) {
                // East is Back's default, so it is allowed there and nowhere else.
                pad_ok = !is_movement(c) && (!is_reserved_pad(*b) || (*b == PONKO_GAMEPAD_EAST && c == Control::back)) &&
                         std::find(seen_pads.begin(), seen_pads.end(), std::int32_t(*b)) == seen_pads.end();
                seen_pads.push_back(std::int32_t(*b));
            }
            if (!key_ok || !pad_ok) return false;
        }
        return true;
    }
};

/// A key as the player reads it: the engine's label on their layout ("Enter",
/// "W", "1"), with Escape shortened to "Esc" as in the hints.
inline std::string key_name(ponko::ctx& c, ponko::key k) {
    std::string label = c.key_label(k);
    return label == "Escape" ? "Esc" : label;
}
/// A gamepad button as the settings screen shows it.
inline std::string pad_name(ponko::gamepad_button b) {
    static const char* const names[] = {"South", "East", "North", "West", "LeftBumper", "RightBumper",
                                        "LeftTrigger", "RightTrigger", "Select", "Start", "LeftStick",
                                        "RightStick", "DPadUp", "DPadDown", "DPadLeft", "DPadRight"};
    const auto i = std::size_t(b);
    return i < sizeof names / sizeof names[0] ? names[i] : "?";
}

/// The input bindings for `controls`: the chosen keys and buttons, the fixed
/// alternates, and the left stick.
inline ponko::action_map bindings_for(const Controls& controls) {
    using ponko::action_binding;
    const ponko::gamepad pad = ponko::any_gamepad;
    ponko::action_map map;
    map.set("move", ponko::action::axis2({
                        action_binding::keys2(controls.key(Control::move_left), controls.key(Control::move_right),
                                              controls.key(Control::move_up), controls.key(Control::move_down)),
                        action_binding::keys2(PONKO_KEY_LEFT, PONKO_KEY_RIGHT, PONKO_KEY_UP, PONKO_KEY_DOWN),
                        action_binding::stick(pad, ponko::stick::left, 0.2f),
                    }));
    for (Control control : ALL_CONTROLS) {
        const char* name = control_action(control);
        if (!name) continue;
        ponko::action a{0, {}};
        a.bindings.push_back(action_binding::key(controls.key(control)).raw);
        if (auto b = controls.pad(control)) a.bindings.push_back(action_binding::button(pad, *b).raw);
        if (control == Control::confirm) a.bindings.push_back(action_binding::key(PONKO_KEY_SPACE).raw);
        if (control == Control::pause) a.bindings.push_back(action_binding::key(PONKO_KEY_P).raw);
        // On a touch screen a tap anywhere starts, resumes, plays again.
        if (control == Control::confirm) a.bindings.push_back(action_binding::gesture(ponko::gesture::tap).raw);
        map.set(name, a);
    }
    return map;
}

/// The default controls.
inline ponko::action_map bindings() { return bindings_for(Controls{}); }

/// The on-screen controls, shown on touch screens only: a stick to move,
/// pause in the corner while a round is on, settings on the title. A tap
/// anywhere else confirms (see bindings_for).
inline ponko::touch_controls touch_controls() {
    return ponko::touch_controls().stick("move").corner_button("pause", "II").corner_button("settings", "Set");
}

// ---- Settings -------------------------------------------------------------------

/// Layout version of the settings file; another version is recovered from.
constexpr std::uint32_t SETTINGS_VERSION = 1;
/// The settings file's name, beside the progress file.
constexpr const char* SETTINGS_FILE = "settings.json";
/// The chosen controls, in the engine's action-map format.
constexpr const char* CONTROLS_FILE = "controls.json";
/// The UI scales the settings offer.
constexpr std::array<float, 4> SCALES{0.75f, 1.0f, 1.25f, 1.5f};

/// What the player chose. A resource.
struct Settings {
    std::uint32_t version = SETTINGS_VERSION;
    /// One of SCALES.
    float ui_scale = 1.0f;
    /// Sound effects, 0..1.
    float volume = 0.8f;
    Controls controls;
    /// The language's code ("en", "ar"); one the game has no table for leaves it in English.
    char language[16] = "en";

    bool is_valid() const {
        return version == SETTINGS_VERSION && std::find(SCALES.begin(), SCALES.end(), ui_scale) != SCALES.end() &&
               std::isfinite(volume) && volume >= 0 && volume <= 1 && controls.is_valid() && language[0] != 0;
    }

    /// Puts settings.json and controls.json into the world's Settings: like the progress file, a missing file is
    /// a first run, and a damaged or impossible one is replaced by the defaults (and kept as .bad).
    static ponko::stored load(ponko::ctx& c) {
        const auto settings = c.storage_load<Settings>(SETTINGS_FILE, [](const Settings& s) { return s.is_valid(); });
        const auto controls = c.storage_load(CONTROLS_FILE, [&](const std::string& text) {
            const Controls read = Controls::from_bindings(ponko::action_map::from_json(text));
            if (!read.is_valid()) throw std::runtime_error("a key twice, or one that can't be chosen");
            c.edit<Settings>([&](Settings& s) { s.controls = read; });
        });
        return (std::max)(settings, controls); // the worse of the two
    }

    void save(ponko::ctx& c) const {
        c.storage_write_json<Settings>(SETTINGS_FILE);
        c.storage_write(CONTROLS_FILE, bindings_for(controls).to_json());
    }
};

/// What happened to the settings files. A resource.
struct SettingsFile {
    ponko::stored load = ponko::stored::missing;
    bool save_failed = false;
};

/// The languages the settings offer, in the order the language button cycles
/// through them: every table the game loaded.
inline std::vector<ponko::string_language> languages(ponko::ctx& c) { return c.languages(); }

/// The language after `current`, wrapping around.
inline std::string next_language(ponko::ctx& c, const std::string& current) {
    const auto all = languages(c);
    if (all.empty()) return "en";
    std::size_t at = 0;
    for (std::size_t i = 0; i < all.size(); ++i)
        if (all[i].code == current) at = i + 1;
    return all[at % all.size()].code;
}

/// Switches the string tables to `settings`' language, or English if the game
/// has no table for it. Keyed UI text follows on the next frame.
inline void apply_language(ponko::ctx& c, const Settings& settings) {
    if (!c.set_language(settings.language)) c.set_language("en");
}

/// The next step of a UI scale: +1 larger, -1 smaller, stopping at the ends.
inline float step_scale(float current, int direction) {
    auto it = std::find(SCALES.begin(), SCALES.end(), current);
    const int index = it == SCALES.end() ? 1 : int(it - SCALES.begin());
    return SCALES[std::size_t(std::clamp(index + direction, 0, int(SCALES.size()) - 1))];
}

// ---- The settings screen --------------------------------------------------------

/// One control's row: its key button and its pad button (ui::none for movement).
struct Row {
    ui::id key = ui::none;
    ui::id pad = ui::none;
};

/// The settings screen's widgets and the rebinding prompt's state. A
/// resource, built the first time the screen opens.
struct SettingsUi {
    ui::id root, prompt, prompt_text, status, scale_label, scale_down, scale_up, volume, reset, back, language;
    Row rows[9];
    /// The strings revision the accessible names were written for.
    std::uint64_t revision;
    /// The screen is pushed on the UI's stack.
    bool open;
    /// A rebinding prompt is open: the next press of `capture_pad`'s device is the answer.
    bool capturing;
    Control capture_control;
    bool capture_pad;
    /// False in the frame the prompt opened: the press that opened it must not answer it.
    bool armed;
};

namespace detail {
/// Changes `node`'s paint with `fn(PonkoUiPaint&)`, starting from what it has.
template<class F> void restyle(ui::tree& t, ui::id node, F fn) {
    PonkoUiPaint p = t.resolved_paint(node);
    fn(p);
    t.set_paint(node, ui::paint(p));
}
inline ui::id keyed_label(ui::tree& t, ui::id parent, const char* key, const ui::layout& l) {
    const ui::id id = t.add_label(parent, "", l);
    t.set_text_key(id, key);
    return id;
}
}  // namespace detail

inline SettingsUi build_settings_ui(ponko::ctx& c, const Settings& settings) {
    auto t = c.ui_retained();
    SettingsUi s{};
    s.root = t.add_panel(ui::none, ui::fill().padding(16).gap(6));
    detail::restyle(t, s.root, [](PonkoUiPaint& p) { p.background = ponko::hex(0x14181f); });
    t.set_name(s.root, "settings");
    const ui::id title = detail::keyed_label(t, s.root, "settings.title", ui::row(40));
    detail::restyle(t, title, [](PonkoUiPaint& p) { p.font_size = 28; });

    ui::id strip = t.add_panel(s.root, ui::row(34).gap(8));
    detail::keyed_label(t, strip, "settings.scale", ui::fixed(150, 34));
    s.scale_down = t.add_button(strip, "-", ui::fixed(40, 34));
    s.scale_label = t.add_label(strip, "", ui::fixed(70, 34));
    t.set_name(s.scale_label, "settings.scale");
    s.scale_up = t.add_button(strip, "+", ui::fixed(40, 34));
    t.set_name(s.scale_up, "settings.scale_up");

    strip = t.add_panel(s.root, ui::row(34).gap(8));
    detail::keyed_label(t, strip, "settings.volume", ui::fixed(150, 34));
    s.volume = t.add_slider(strip, settings.volume, ui::fixed(240, 34));

    strip = t.add_panel(s.root, ui::row(34).gap(8));
    detail::keyed_label(t, strip, "settings.language", ui::fixed(150, 34));
    s.language = t.add_button(strip, "", ui::fixed(160, 34));
    t.set_name(s.language, "settings.language");

    const ui::id hint = detail::keyed_label(t, s.root, "settings.hint", ui::row(52));
    detail::restyle(t, hint, [](PonkoUiPaint& p) { p.font_size = 16; p.wrap = true; });
    const ui::id scroll = t.add_scroll(s.root, ui::fill());
    const ui::id list = t.add_panel(scroll, ui::layout().column().gap(4).width(ui::percent(0.95f)));
    for (Control control : ALL_CONTROLS) {
        strip = t.add_panel(list, ui::row(32).gap(8));
        detail::keyed_label(t, strip, control_key(control), ui::fixed(150, 32));
        Row& row = s.rows[std::size_t(control)];
        row.key = t.add_button(strip, "", ui::fixed(120, 32));
        if (is_movement(control)) detail::keyed_label(t, strip, "settings.left_stick", ui::fixed(120, 32));
        else row.pad = t.add_button(strip, "", ui::fixed(120, 32));
    }

    strip = t.add_panel(s.root, ui::row(36).gap(8));
    s.reset = t.add_button(strip, "", ui::fixed(190, 36));
    t.set_text_key(s.reset, "settings.reset");
    s.back = t.add_button(strip, "", ui::fixed(120, 36));
    t.set_text_key(s.back, "settings.back");
    t.set_name(s.back, "settings.back");
    s.status = t.add_label(s.root, "", ui::row(24));
    detail::restyle(t, s.status, [](PonkoUiPaint& p) { p.font_size = 16; });

    // The prompt: a modal screen with nothing to focus, so no key can press a
    // button behind it; Escape and East pop it (the engine does that).
    s.prompt = t.add_panel(ui::none, ui::centered(460, 110).padding(16).gap(8));
    detail::restyle(t, s.prompt, [](PonkoUiPaint& p) { p.background = ponko::hex(0x2b3240); });
    s.prompt_text = t.add_label(s.prompt, "", ui::fixed(420, 78));
    detail::restyle(t, s.prompt_text, [](PonkoUiPaint& p) { p.wrap = true; });
    // The screen fades in and out; the prompt grows into place.
    const auto fade = ui::screen_fade(0.15f);
    t.set_screen_transition(s.root, fade, ui::screen_fade(0.1f));
    auto zoom = ui::screen_zoom(0.9f, 0.12f);
    zoom.opacity = 0.0f;   // and fades (Rust `with_fade`)
    t.set_screen_transition(s.prompt, zoom, fade);
    return s;
}

/// Shows the current settings in the labels and buttons: the scale and volume
/// from `settings`, the keys and buttons read back from the installed
/// bindings, and the names a screen reader says, in the current language.
inline void refresh(ponko::ctx& c, SettingsUi& s, const Settings& settings) {
    auto t = c.ui_retained();
    s.revision = c.strings_revision();
    t.set_text(s.scale_label, (c.format_number(double(settings.ui_scale) * 100.0, 0) + "%").c_str());
    t.set_value(s.volume, settings.volume);
    t.set_accessible_name(s.scale_down, c.format("settings.smaller").c_str());
    t.set_accessible_name(s.scale_up, c.format("settings.larger").c_str());
    t.set_accessible_name(s.volume, c.format("settings.volume").c_str());
    std::string language = c.language();
    for (const auto& l : languages(c))
        if (l.code == language) language = l.name;
    t.set_text(s.language, language.c_str());
    t.set_accessible_name(s.language, (c.format("settings.language") + ": " + language).c_str());
    const Controls bound = Controls::from_bindings(c.actions());
    // A button's name is its text unless told otherwise; "Enter" alone says nothing.
    for (Control control : ALL_CONTROLS) {
        const Row& row = s.rows[std::size_t(control)];
        const std::string key = key_name(c, bound.key(control));
        const std::string label = c.format(control_key(control));
        t.set_text(row.key, key.c_str());
        t.set_accessible_name(row.key, c.format("settings.key_name", {ponko::arg("control", label.c_str()),
                                                                      ponko::arg("key", key.c_str())}).c_str());
        auto button = bound.pad(control);
        if (row.pad != ui::none && button) {
            const std::string name = pad_name(*button);
            t.set_text(row.pad, name.c_str());
            t.set_accessible_name(row.pad, c.format("settings.pad_name", {ponko::arg("control", label.c_str()),
                                                                          ponko::arg("button", name.c_str())}).c_str());
        }
    }
}

/// Installs the bindings and scale of `settings`.
inline void apply(ponko::ctx& c, const Settings& settings) {
    c.set_actions(bindings_for(settings.controls));
    c.ui_retained().set_scale(settings.ui_scale);
}

/// Writes the settings and returns to the title screen. Called by rules.
inline void leave_settings(ponko::ctx& c) {
    const Settings settings = c.resource<Settings>();
    bool failed = false;
    if (c.storage_is_available()) {
        try {
            settings.save(c);
        } catch (const ponko::error&) {
            failed = true;
        }
    }
    c.edit<SettingsFile>([&](SettingsFile& f) { f.save_failed = failed; });
    c.set_state(Screen::title);
}

/// The sentence a refused key or button gets, in the current language.
inline std::string refusal(ponko::ctx& c, Refused refused, const std::string& name) {
    switch (refused.why) {
    case Refusal::reserved: return c.format("refused.reserved", {ponko::arg("key", name.c_str())});
    case Refusal::fixed: return c.format("refused.fixed", {ponko::arg("key", name.c_str())});
    case Refusal::in_use: {
        const std::string other = c.format(control_key(refused.other));
        return c.format("refused.in_use", {ponko::arg("key", name.c_str()), ponko::arg("control", other.c_str())});
    }
    case Refusal::no_button: return c.format("refused.no_button");
    case Refusal::none: break;
    }
    return "";
}

inline void click(ponko::ctx& c, SettingsUi& s, ui::id id) {
    auto t = c.ui_retained();
    if (id == s.back) {
        c.send(CloseSettings{});
    } else if (id == s.scale_down || id == s.scale_up) {
        Settings settings = c.resource<Settings>();
        settings.ui_scale = step_scale(settings.ui_scale, id == s.scale_up ? 1 : -1);
        c.set_resource(settings);
        t.set_scale(settings.ui_scale);
        refresh(c, s, settings);
    } else if (id == s.language) {
        Settings settings = c.resource<Settings>();
        ponko::set_text(settings.language, next_language(c, settings.language));
        c.set_resource(settings);
        apply_language(c, settings);
        refresh(c, s, settings);
    } else if (id == s.reset) {
        // The language is not a control: Reset keeps it.
        Settings settings;
        ponko::set_text(settings.language, c.resource<Settings>().language);
        apply(c, settings);
        refresh(c, s, settings);
        c.set_resource(settings);
        t.set_text_key(s.status, "settings.restored");
    } else {
        for (Control control : ALL_CONTROLS) {
            const Row& row = s.rows[std::size_t(control)];
            if (id != row.key && id != row.pad) continue;
            const bool pad = id == row.pad;
            const std::string name = c.format(control_key(control));
            t.set_text_key(s.prompt_text, pad ? "settings.prompt_pad" : "settings.prompt_key",
                           {ponko::arg("control", name.c_str())});
            t.push_modal(s.prompt);
            s.capturing = true;
            s.capture_control = control;
            s.capture_pad = pad;
            s.armed = false;
            return;
        }
    }
}

/// While the prompt is open: the first new press of the device it asked for
/// is the answer. The engine reports every key and button that went down this
/// frame, so the screen polls none of them.
inline void capture_press(ponko::ctx& c, SettingsUi& s) {
    if (!s.armed) {
        s.armed = true;
        return;
    }
    std::optional<ponko::pressed_input> press;
    for (const auto& p : c.pressed_this_frame()) {
        if ((s.capture_pad && p.is_gamepad_button()) || (!s.capture_pad && p.is_key())) {
            press = p;
            break;
        }
    }
    if (!press) return;
    const std::string name = s.capture_pad ? pad_name(press->button()) : key_name(c, press->key());
    // What is bound now, read back from the installed map: no copy to drift.
    Controls controls = Controls::from_bindings(c.actions());
    const Refused result = s.capture_pad ? controls.set_pad(s.capture_control, press->button())
                                         : controls.set_key(s.capture_control, press->key());
    auto t = c.ui_retained();
    if (result.why == Refusal::none) {
        // Replace only the action this control feeds; its id stays valid.
        const char* action = control_action(s.capture_control);
        if (!action) action = "move";
        c.set_action(action, *bindings_for(controls).get(action));
        // The saved copy is read back from the map, too.
        Settings settings = c.resource<Settings>();
        settings.controls = Controls::from_bindings(c.actions());
        refresh(c, s, settings);
        c.set_resource(settings);
        const std::string control = c.format(control_key(s.capture_control));
        t.set_text_key(s.status, "settings.bound", {ponko::arg("control", control.c_str()), ponko::arg("key", name.c_str())});
        t.pop_screen();   // the prompt
        s.capturing = false;
    } else {
        // Stay in the prompt and say why: pressing Escape still cancels.
        t.set_text(s.prompt_text, refusal(c, result, name).c_str());
    }
}

/// Frame system: the settings screen. Runs after the engine has processed this
/// frame's UI input, so the focus has moved and the events are waiting. It
/// opens the screen when the game is on Screen::settings, turns the UI's
/// events into changes of the Settings (and a CloseSettings for Back or
/// Escape), runs the rebinding prompt, and closes the screen again when the
/// game has left it.
inline void settings_ui(ponko::ctx& c) {
    const bool on_screen = screen(c) == Screen::settings;
    auto existing = c.world().try_resource<SettingsUi>();
    if (!existing) {
        if (!on_screen) return;
        existing = build_settings_ui(c, c.resource<Settings>());
    }
    SettingsUi s = *existing;
    auto t = c.ui_retained();
    if (!on_screen) {
        if (s.open) {
            // Left through the Back button (or Escape): take the screens off the stack.
            while (t.top_screen()) t.pop_screen();
            s.open = false;
            s.capturing = false;
        }
        c.set_resource(s);
        return;
    }
    if (!s.open) {
        refresh(c, s, c.resource<Settings>());
        t.set_text(s.status, "");
        t.push_modeless(s.root);
        s.open = true;
    }
    // One at a time: the handlers change the tree between events.
    while (auto event = t.next_event()) {
        if (event->kind == ui::event_kind::clicked) {
            click(c, s, event->node);
        } else if (event->kind == ui::event_kind::changed && event->node == s.volume) {
            const float volume = std::clamp(t.value(s.volume), 0.0f, 1.0f);
            c.edit<Settings>([&](Settings& settings) { settings.volume = volume; });
        } else if (event->kind == ui::event_kind::screen_popped && event->node == s.prompt) {
            s.capturing = false;
        } else if (event->kind == ui::event_kind::screen_popped && event->node == s.root) {
            // Escape (or East) on the settings screen: leave, as the Back button does.
            s.open = false;
            c.send(CloseSettings{});
        }
    }
    if (s.capturing) capture_press(c, s);
    // A table reloaded while the screen is up: the spoken names follow.
    if (s.revision != c.strings_revision()) refresh(c, s, c.resource<Settings>());
    c.set_resource(s);
}

// ---- Rules ------------------------------------------------------------------------

/// Plays one of the sound effects at the saved volume.
inline void sfx(ponko::ctx& c, ponko::sound Sounds::*pick) {
    const Sounds sounds = c.resource<Sounds>();
    const float volume = c.resource<Settings>().volume;
    if (volume > 0) {
        auto params = ponko::sound_defaults();
        params.volume = volume;
        c.play_sound(sounds.*pick, params);
    }
}

/// Entering playing (from the title, the result screen, or a restart): clears
/// the field, then places the player in the middle and the coins at random
/// spots for the next round. The spots come from the context's seeded random
/// numbers, so a given seed and round number always give one layout.
inline void new_round(ponko::ctx& c) {
    auto w = c.world();
    const std::uint32_t number = w.resource<Round>().number + 1;
    w.clear();
    const Art art = w.resource<Art>();
    ponko::rng rng = c.random().stream(number);
    // The disc and the coin picture are 16 units in radius.
    w.spawn(ponko::transform_at(ARENA / 2.0f, 0, {PLAYER_RADIUS / 16, PLAYER_RADIUS / 16}),
            ponko::sprite_of(art.disc, ponko::hex(0x3a86ff)), Player{});
    for (std::uint32_t i = 0; i < COINS; ++i) {
        const vec2 at = rng.in_rect({{40, 40}, ARENA - vec2{40, 40}});
        w.spawn(ponko::transform_at(at, 0, {COIN_RADIUS / 16, COIN_RADIUS / 16}), ponko::sprite_of(art.coin), Coin{});
    }
    w.set_resource(Round{0, ROUND_SECONDS, number, false});
}

/// Ends the round: records the result in the saved progress (and the file)
/// and shows the result screen.
inline void finish_round(ponko::ctx& c, Outcome outcome) {
    Round round = c.resource<Round>();
    Progress progress = c.resource<Progress>();
    round.new_best = progress.record(outcome, round.collected, ROUND_SECONDS - round.time_left);
    c.set_resource(progress);
    c.set_resource(round);
    bool failed = false;
    if (c.storage_is_available()) {
        try {
            Progress::save(c);
        } catch (const ponko::error&) {
            failed = true;
        }
    }
    c.edit<SaveFile>([&](SaveFile& f) { f.save_failed = failed; });
    sfx(c, outcome == Outcome::won ? &Sounds::win : &Sounds::lose);
    c.set_state(outcome == Outcome::won ? Screen::result_won : Screen::result_lost);
}

/// One tick of a running round: move, pick up coins, run the clock, end the
/// round when it is won or the time is up.
inline void play(ponko::ctx& c, vec2 direction) {
    auto w = c.world();
    // Move, clamped to the arena. A diagonal is not faster than a straight line.
    const vec2 step = ponko::clamp_length(direction, 1.0f) * (SPEED * c.dt());
    vec2 player{0, 0};
    w.each<ponko::with<Player>>([&](ponko::transform2d& t) {
        t.position = ponko::clamp(t.position + step, {0, 0}, ARENA);
        player = t.position;
    });
    // Pick up the coins the player touches.
    const float reach = PLAYER_RADIUS + COIN_RADIUS;
    std::vector<ponko::entity> touched;
    w.each<ponko::with<Coin>>([&](ponko::entity e, const ponko::transform2d& t) {
        if (ponko::distance(t.position, player) <= reach) touched.push_back(e);
    });
    for (auto e : touched) w.despawn(e);
    if (!touched.empty()) sfx(c, &Sounds::pickup);

    Round round = c.resource<Round>();
    round.collected += std::uint32_t(touched.size());
    round.time_left = std::max(round.time_left - c.dt(), 0.0f);
    c.set_resource(round);
    if (round.collected >= COINS) finish_round(c, Outcome::won);
    else if (round.time_left <= 0) finish_round(c, Outcome::lost);
}

/// Sim system: the whole game, one fixed step at a time. What a button does
/// depends on the screen (a new screen shows from the next tick on):
///
/// | Screen   | confirm    | restart    | pause  | back  | settings      |
/// |----------|------------|------------|--------|-------|---------------|
/// | title    | play       |            | quit   | quit  | open settings |
/// | playing  |            | new round  | pause  |       |               |
/// | paused   | resume     | new round  | resume | title |               |
/// | result   | play again | play again | title  | title |               |
/// | settings |            |            |        |       |               |
///
/// The pause menu has a button for each of its three. "Resume", and Escape,
/// close it and with it the state. The settings screen is the retained UI's:
/// only CloseSettings (its Back button or Escape) leaves it, see settings_ui.
inline void rules(ponko::ctx& c) {
    // A press is true in exactly one tick, however many frames are drawn.
    const Act act = c.resource<Act>();
    const bool confirm = c.action_pressed(act.confirm), restart = c.action_pressed(act.restart);
    const bool pause = c.action_pressed(act.pause), back = c.action_pressed(act.back);
    const bool settings = c.action_pressed(act.settings);
    const bool close_settings = !c.read<CloseSettings>().empty();
    auto t = c.ui_retained();
    const auto menu = t.file_screen(PAUSE_MENU);
    const bool menu_restart = menu && t.action(*menu, "restart"), menu_title = menu && t.action(*menu, "title");

    const Screen on = screen(c);
    switch (on) {
    case Screen::title:
        if (confirm) {
            sfx(c, &Sounds::select);
            c.set_state(Screen::playing);
        } else if (settings) {
            sfx(c, &Sounds::select);
            c.set_state(Screen::settings);
        } else if (pause || back) {
            c.quit();
        }
        break;
    case Screen::settings:
        if (close_settings) leave_settings(c);
        break;
    case Screen::playing:
        if (pause) c.push_state(Screen::paused);
        else if (restart) c.set_state(Screen::playing);
        else play(c, c.action_axis2(act.movement));
        break;
    case Screen::paused:
        if (back || menu_title) c.set_state(Screen::title);
        else if (restart || menu_restart) c.set_state(Screen::playing);
        else if (pause || confirm) c.pop_state();
        break;
    case Screen::result_won:
    case Screen::result_lost:
        if (confirm || restart) c.set_state(Screen::playing);
        else if (pause || back) c.set_state(Screen::title);
        break;
    }
}

/// Taps key: rules sees the press later in this tick.
inline void press(ponko::ctx& c, ponko::key key) {
    c.feed_input(ponko::input_event::key(key, true));
    c.feed_input(ponko::input_event::key(key, false));
}

/// Holds the left stick this way until the next call.
inline void steer(ponko::ctx& c, vec2 direction) {
    c.feed_input(ponko::input_event::axis(ponko::gamepad{0}, ponko::gamepad_axis::PONKO_GAMEPAD_LEFT_STICK_X, direction.x));
    c.feed_input(ponko::input_event::axis(ponko::gamepad{0}, ponko::gamepad_axis::PONKO_GAMEPAD_LEFT_STICK_Y, direction.y));
}

/// Walks straight to the nearest coin: the scripted player of the smoke run and the tests.
inline void chase_nearest_coin(ponko::ctx& c) {
    auto w = c.world();
    vec2 player{0, 0};
    w.each<ponko::with<Player>>([&](const ponko::transform2d& t) { player = t.position; });
    std::optional<vec2> nearest;
    w.each<ponko::with<Coin>>([&](const ponko::transform2d& t) {
        if (!nearest || ponko::distance(t.position, player) < ponko::distance(*nearest, player)) nearest = t.position;
    });
    steer(c, nearest ? ponko::normalize_or(*nearest - player, {0, 0}) : vec2{0, 0});
}

/// Frame system: shows the on-screen buttons that do something on this screen.
inline void show_touch_controls(ponko::ctx& c) {
    const Screen on = screen(c);
    const Act act = c.resource<Act>();
    c.set_touch_control_shown(act.pause, on == Screen::playing);
    c.set_touch_control_shown(act.settings, on == Screen::title);
}

// ---- Drawing ----------------------------------------------------------------------

/// A short sine tone gliding from `from` to `to` Hz, fading out: a sound
/// effect made in code, so the game needs no sound files.
inline ponko::sound tone(ponko::ctx& c, float from, float to, float seconds) {
    constexpr std::uint32_t RATE = 44100;
    const std::size_t count = std::size_t(float(RATE) * seconds);
    std::vector<float> samples(count);
    float phase = 0;
    for (std::size_t i = 0; i < count; ++i) {
        const float t = float(i) / float(count);
        phase += (from + (to - from) * t) * 6.28318530717958647692f / float(RATE);
        samples[i] = std::sin(phase) * (1.0f - t) * 0.25f;
    }
    return c.create_sound(RATE, samples.data(), samples.size());
}

/// A white 32x32 disc, generated here so the game needs no image files.
/// Sprites tint and scale it into the player.
inline ponko::texture disc(ponko::ctx& c) {
    constexpr std::uint32_t SIZE = 32;
    std::vector<std::uint8_t> rgba;
    rgba.reserve(SIZE * SIZE * 4);
    for (std::uint32_t y = 0; y < SIZE; ++y) {
        for (std::uint32_t x = 0; x < SIZE; ++x) {
            const float d = ponko::length(vec2{float(x) + 0.5f - SIZE / 2.0f, float(y) + 0.5f - SIZE / 2.0f});
            const float alpha = std::clamp(SIZE / 2.0f - d, 0.0f, 1.0f);   // soft 1 px edge
            for (std::uint8_t v : {std::uint8_t(255), std::uint8_t(255), std::uint8_t(255), std::uint8_t(alpha * 255.0f)})
                rgba.push_back(v);
        }
    }
    return c.create_texture(SIZE, SIZE, rgba.data(), rgba.size());
}

/// One line of text on a screen.
struct Line {
    std::string text;
    float size;
    ponko::color color;
};

/// The text of the current screen, top to bottom, in the current language.
/// Changes nothing, so a test can check what the player would read.
inline std::vector<Line> screen_lines(ponko::ctx& c) {
    const ponko::color gold = ponko::hex(0xffbe0b), green = ponko::hex(0x8ac926), red = ponko::hex(0xff595e), white = ponko::colors::white;
    const Progress progress = c.resource<Progress>();
    const SaveFile save = c.resource<SaveFile>();
    const Settings settings = c.resource<Settings>();
    auto key = [&](Control control) { return key_name(c, settings.controls.key(control)); };
    using ponko::arg;
    std::string best;
    if (progress.rounds_played == 0) {
        best = c.format("title.no_rounds");
    } else {
        const std::string time = progress.has_best_time
                                     ? c.format("progress.seconds", {arg("seconds", double(progress.best_time))})
                                     : c.format("progress.none");
        best = c.format("progress.best", {arg("time", time.c_str()), arg("coins", int(progress.best_coins)),
                                          arg("total", int(COINS)), arg("won", int(progress.rounds_won)),
                                          arg("played", int(progress.rounds_played))});
    }
    std::vector<Line> lines;
    const Screen on = screen(c);
    switch (on) {
    // The settings and the pause menu are the retained UI's; a round shows only the HUD.
    case Screen::playing:
    case Screen::settings:
    case Screen::paused:
        return {};
    case Screen::title: {
        lines.push_back({c.format("title.name"), 56, gold});
        lines.push_back({c.format("title.goal", {arg("count", int(COINS)), arg("seconds", int(ROUND_SECONDS))}), 20, white});
        lines.push_back({best, 20, white});
        if (save.load == ponko::stored::recovered) lines.push_back({c.format("title.progress_reset"), 20, red});
        if (c.resource<SettingsFile>().load == ponko::stored::recovered) lines.push_back({c.format("title.settings_reset"), 20, red});
        const std::string confirm = key(Control::confirm), open = key(Control::settings), pause = key(Control::pause);
        lines.push_back({c.format("title.keys_quit", {arg("confirm", confirm.c_str()), arg("settings", open.c_str()),
                                                      arg("pause", pause.c_str())}),
                         20, white});
        break;
    }
    case Screen::result_won:
    case Screen::result_lost: {
        const Round round = c.resource<Round>();
        if (on == Screen::result_won) {
            lines.push_back({c.format("result.won"), 48, green});
            lines.push_back({c.format("result.time", {arg("seconds", double(ROUND_SECONDS - round.time_left))}), 24, white});
        } else {
            lines.push_back({c.format("result.lost"), 48, red});
            lines.push_back({c.format("result.coins", {arg("count", int(round.collected)), arg("total", int(COINS))}), 24, white});
        }
        if (round.new_best) lines.push_back({c.format("result.new_best"), 24, gold});
        lines.push_back({best, 20, white});
        const std::string confirm = key(Control::confirm), back = key(Control::back);
        lines.push_back({c.format("result.keys", {arg("confirm", confirm.c_str()), arg("back", back.c_str())}), 20, white});
        break;
    }
    }
    if (save.save_failed) lines.push_back({c.format("save.failed"), 20, red});
    return lines;
}

/// How the lines of a screen come in: they fade in and rise into place, on the
/// UI clock, so they come in the same way on a paused round.
inline ui::transition menu_in() { return ui::make_transition(0.25f); }
/// How far the lines rise as they come in, at UI scale 1.
constexpr float MENU_RISE = 12.0f;

/// The lines of which screen are shown, since when on the UI clock, and how far
/// they have come in (0 when the screen has just changed, 1 once its lines are in).
struct MenuFade {
    bool has_screen = false;
    Screen screen = Screen::title;
    double since = 0;
    float shown = 0;
};

/// How far the current screen's lines have come in, 0 to 1.
inline float menu_fade(ponko::ctx& c) {
    auto t = c.ui_retained();
    const double now = t.clock();
    const Screen current = screen(c);
    MenuFade fade = c.resource<MenuFade>();
    if (!fade.has_screen || fade.screen != current) {
        fade.has_screen = true;
        fade.screen = current;
        fade.since = now;
    }
    fade.shown = t.reduced_motion() ? 1.0f : ui::progress(menu_in(), float(now - fade.since));
    c.set_resource(fade);
    return fade.shown;
}

/// Frame system: the text on top of the sprites, at the player's UI scale,
/// with the current language's font (the built-in one for English).
inline void hud(ponko::ctx& c) {
    const float shown = menu_fade(c);
    const float scale = c.resource<Settings>().ui_scale;
    const ponko::font font = c.language_font().value_or(ponko::font{});
    auto params = [&](float size, ponko::color color) {
        auto p = ponko::text_defaults();
        p.font = font;
        p.size = size;
        p.color = color;
        return p;
    };
    if (c.in_state_stack(Screen::playing)) {
        const Round round = c.resource<Round>();
        const std::string status = c.format("hud.status", {ponko::arg("round", int(round.number)),
                                                           ponko::arg("count", int(round.collected)),
                                                           ponko::arg("total", int(COINS)),
                                                           ponko::arg("seconds", double(round.time_left))});
        // Right to left, the status line starts at the right edge.
        const float width = c.measure_text(status.c_str(), font, 20 * scale).x;
        const float x = c.language_is_rtl() ? ARENA.x - 12 * scale - width : 12 * scale;
        c.draw_text(status.c_str(), {x, 8 * scale}, params(20 * scale, ponko::colors::white));
    }
    // The block of lines, centred on the arena.
    const auto lines = screen_lines(c);
    float height = 0;
    for (const auto& l : lines) height += l.size * scale * 1.5f;
    float y = (ARENA.y - height) / 2 + MENU_RISE * scale * (1 - shown);
    for (const auto& l : lines) {
        const float size = l.size * scale;
        const float width = c.measure_text(l.text.c_str(), font, size).x;
        ponko::color color = l.color;
        color.a *= shown;
        c.draw_text(l.text.c_str(), {(ARENA.x - width) / 2, y}, params(size, color));
        y += size * 1.5f;
    }
}

// ---- Plugins -------------------------------------------------------------------

/// Layer 1: the controls. The rules read them by name, see rules.
struct PlayerInput {
    void build(ponko::game& g) { g.add(ponko::phase::frame, show_touch_controls, "coin_dash::show_touch_controls"); }
    void setup(ponko::ctx& c) {
        // The default controls; the ids stay valid when the settings (or a rebinding) replace them.
        c.set_actions(bindings());
        c.set_resource(Act{c.action_id("move"), c.action_id("confirm"), c.action_id("restart"), c.action_id("pause"),
                   c.action_id("back"), c.action_id("settings")});
        c.set_touch_controls(touch_controls());
    }
};

/// The player's choices (UI scale, volume, controls, language): loaded at
/// startup, changed on the settings screen.
struct SettingsScreen {
    void build(ponko::game& g) { g.add(ponko::phase::frame, settings_ui, "coin_dash::settings_ui"); }
    void setup(ponko::ctx& c) {
        for (const char* table : LANGUAGES) c.load_strings(table);
        c.world().reflect_resource<Settings>({ponko::field("version", &Settings::version), ponko::field("ui_scale", &Settings::ui_scale),
                                              ponko::field("volume", &Settings::volume), ponko::field("language", &Settings::language)});
        const ponko::stored load = Settings::load(c);
        const auto loaded = c.resource<Settings>();
        c.set_actions(bindings_for(loaded.controls));
        auto t = c.ui_retained();
        t.set_scale(loaded.ui_scale);
        // The settings screen's controls ease between their states.
        ui::theme_ex theme = t.theme_ex();
        theme.transition = ui::make_transition(0.12f);
        theme.press_scale = 0.97f;
        t.set_theme(theme);
        apply_language(c, loaded);
        c.set_resource(SettingsFile{load, false});
    }
};

// ANCHOR: rules_plugin
/// Layer 2: the rules, on the fixed tick, the screens and the resources they
/// own. The game starts on the title screen with the progress loaded.
struct Rules {
    void build(ponko::game& g) {
        g.state(Screen::title)
            .on_enter(Screen::title, [](ponko::ctx& c) { c.world().clear(); })
            .on_enter(Screen::playing, new_round)
            .state_screen_file(Screen::paused, PAUSE_MENU, ui::screen_mode::modal)
            .add(ponko::phase::after_physics, rules, "coin_dash::rules");
    }
    void setup(ponko::ctx& c) {
        auto w = c.world();
        w.reflect_resource<Round>({ponko::field("collected", &Round::collected), ponko::field("time_left", &Round::time_left),
                                   ponko::field("number", &Round::number), ponko::field("new_best", &Round::new_best)});
        w.reflect_resource<Progress>({ponko::field("version", &Progress::version),
                                      ponko::field("best_time", &Progress::best_time),
                                      ponko::field("has_best_time", &Progress::has_best_time),
                                      ponko::field("best_coins", &Progress::best_coins),
                                      ponko::field("rounds_played", &Progress::rounds_played),
                                      ponko::field("rounds_won", &Progress::rounds_won)});
        c.set_resource(Round{});
        c.set_resource(SaveFile{Progress::load(c), false});
    }
};
// ANCHOR_END: rules_plugin

/// Layer 3: the pictures, the text and the sound effects. The sprites
/// themselves are drawn by the engine's built-in sprite system.
struct Drawing {
    void build(ponko::game& g) { g.add(ponko::phase::frame, hud, "coin_dash::hud"); }
    void setup(ponko::ctx& c) {
        c.set_resource(MenuFade{});
        c.clear(ponko::hex(0x14181f));
        c.set_resource(Art{disc(c), c.load_texture(COIN_ASSET)});
        c.set_resource(Sounds{tone(c, 880, 1320, 0.10f), tone(c, 523, 1047, 0.45f), tone(c, 330, 140, 0.45f),
                      tone(c, 660, 660, 0.05f)});
    }
};

// ANCHOR: whole_game
/// The whole game: its layers, each a plugin of its own. Startup is the
/// plugins' setup, in this order.
struct CoinDash {
    void build(ponko::game& g) { g.plugin(PlayerInput{}).plugin(SettingsScreen{}).plugin(Rules{}).plugin(Drawing{}); }
};

/// The window's title.
constexpr const char* TITLE = "Coin Dash";

/// Makes `g` (a ponko::game(TITLE, ARENA)) the game, ready for run or
/// run_headless: CoinDash with progress and settings in the player's data
/// folder (PONKO_DATA_DIR moves it).
inline ponko::game& build(ponko::game& g) { return g.seed(SEED).app_id(APP_ID).plugin(CoinDash{}); }
// ANCHOR_END: whole_game

}  // namespace coin_dash
