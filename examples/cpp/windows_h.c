/* ponko.h after windows.h: the structs keep their size, and the camera's near
 * and far planes can be set. */
#include "windows_h.h"
#include "ponko.h"
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#define CHECK(x) do { if (!(x)) { fprintf(stderr, "failed line %d: %s\n", __LINE__, #x); abort(); } } while (0)

_Static_assert(sizeof(PonkoCamera3D) == 40, "PonkoCamera3D keeps its size after windows.h");
_Static_assert(offsetof(PonkoCamera3D, near_plane) == 32 && offsetof(PonkoCamera3D, far_plane) == 36, "both planes are there");
_Static_assert(sizeof(PonkoCamera3DEx) == 56, "PonkoCamera3DEx keeps its size after windows.h");
_Static_assert(sizeof(PonkoViewModel) == 24, "PonkoViewModel keeps its size after windows.h");

static void setup(PonkoCtx *ctx, void *user) {
    (void)user;
    PonkoCamera3DEx camera = {.struct_size = sizeof camera, .version = PONKO_CAMERA3D_EX_VERSION};
    CHECK(ponko_ctx_camera3d_ex(ctx, &camera) == PONKO_OK);
    camera.camera.near_plane = 0.25f;
    camera.camera.far_plane = 750;
    CHECK(ponko_ctx_set_camera3d_ex(ctx, &camera) == PONKO_OK);
    PonkoCamera3DEx now = {.struct_size = sizeof now, .version = PONKO_CAMERA3D_EX_VERSION};
    CHECK(ponko_ctx_camera3d_ex(ctx, &now) == PONKO_OK);
    CHECK(now.camera.near_plane == 0.25f && now.camera.far_plane == 750);
}

int main(void) {
    PonkoWorld *world = NULL;
    PonkoGame *game = ponko_game_new("windows.h", 1, 1);
    CHECK(ponko_game_run_headless(game, 1, setup, NULL, &world) == PONKO_OK);
    CHECK(ponko_world_free(world) == PONKO_OK);
    return 0;
}
