// ponko.hpp after windows.h without NOMINMAX: it compiles, and the camera's
// near and far planes can be set.
#include "windows_h.h"
#include "ponko.hpp"

static_assert(sizeof(PonkoCamera3DEx) == 56, "PonkoCamera3DEx keeps its size after windows.h");
static_assert(sizeof(PonkoViewModel) == 24, "PonkoViewModel keeps its size after windows.h");

int main() {
    ponko::game game("windows.h", 1, 1);
    bool set = false;
    game.run_headless(1, [&](ponko::ctx& ctx) {
        auto camera = ctx.camera3d_ex();
        camera.camera.near_plane = 0.25f;
        camera.camera.far_plane = 750;
        ctx.set_camera3d(camera);
        set = ctx.camera3d_ex().camera.near_plane == 0.25f && ctx.camera3d_ex().camera.far_plane == 750;
    });
    return set ? 0 : 1;
}
