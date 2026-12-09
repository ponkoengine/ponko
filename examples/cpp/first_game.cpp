// The whole first C++ game of the guide ("C and C++", "A first program
// from the archive"): the first game of Getting started with its header and
// a main. It opens a window; build it as in the guide or with this folder's
// CMakeLists.txt, which copies assets/ (crab.png) next to it.
// ANCHOR: program
#include "ponko.hpp"

static void my_game() {
    ponko::texture crab{};
    ponko::vec2 pos{400, 300};
    ponko::game("My Game", 800, 600)
        .system([&](ponko::ctx& ctx) {
            if (ctx.key_down(PONKO_KEY_RIGHT)) pos.x += 200 * ctx.dt();
            if (ctx.key_down(PONKO_KEY_LEFT))  pos.x -= 200 * ctx.dt();
            if (ctx.key_pressed(PONKO_KEY_ESCAPE)) ctx.quit();
            ctx.draw(crab, pos);
        })
        .run([&](ponko::ctx& ctx) { crab = ctx.load_texture("crab.png"); });
}

int main() { my_game(); }
// ANCHOR_END: program
