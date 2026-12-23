/* A program built against C ABI 2: compiled against the ponko.h that v0.2.0
 * shipped, linked to the current library. ABI 3 can't run it, so every way
 * such a program meets the library has to say so instead of crashing: the
 * version check, a call ABI 3 removed, a function that returned a struct ABI 3
 * changed, and a call that takes one (the guide's "The 1.0 C ABI"). */
#include "ponko.h"
#include <stdio.h>
#include <string.h>

#define CHECK(x) do { if (!(x)) { fprintf(stderr, "abi2_client failed: %s (line %d): %s\n", #x, __LINE__, ponko_last_error()); return 1; } } while (0)
#define CHECK_IN(x) do { if (!(x)) { fprintf(stderr, "abi2_client failed: %s (line %d): %s\n", #x, __LINE__, ponko_last_error()); failed = 1; } } while (0)

static int failed = 0;

static bool says(const char *part) { return strstr(ponko_last_error(), part) != NULL; }

static void setup(PonkoCtx *ctx, void *user) {
    (void)user;
    /* Removed: the error names the reason and the call to use. */
    PonkoLighting light;
    CHECK_IN(ponko_ctx_lighting(ctx, &light) == PONKO_INVALID_ARGUMENT);
    CHECK_IN(says("C ABI 2") && says("rebuild") && says("ponko_ctx_lighting_ex"));
    bool found = true;
    PonkoHit3D hit;
    PonkoVec3 down = {0, -1, 0};
    CHECK_IN(ponko_ctx_cast_ray3d(ctx, down, down, 10, ponko_query_filter3d(), &found, &hit) == PONKO_INVALID_ARGUMENT);
    CHECK_IN(says("ponko_ctx_cast_ray3d_ex"));

    /* Draw and text options have a header now: refused as the old default
     * call gives them, and as a program fills them in by hand. */
    PonkoTexture texture = {0};
    PonkoVec2 at = {0, 0};
    PonkoDrawParams draw = ponko_draw_params_default();
    CHECK_IN(says("ponko_draw_params_defaults"));
    CHECK_IN(ponko_ctx_draw_ex(ctx, texture, at, &draw) == PONKO_INVALID_ARGUMENT && says("C ABI 2"));
    draw.scale.x = draw.scale.y = 1;
    CHECK_IN(ponko_ctx_draw_ex(ctx, texture, at, &draw) == PONKO_INVALID_ARGUMENT && says("C ABI 2"));
    PonkoTextParams text = ponko_text_params_default();
    text.size = 16;
    CHECK_IN(ponko_ctx_draw_text_ex(ctx, "hi", at, &text) == PONKO_INVALID_ARGUMENT && says("C ABI 2"));
}

int main(void) {
    /* What STABILITY.md tells programs to compare at startup. */
    CHECK(PONKO_ABI_VERSION == 2 && ponko_abi_version() == 3);
    PonkoGame *game = ponko_game_new("abi 2 client", 64, 64);
    CHECK(game != NULL);
    PonkoWorld *world = NULL;
    CHECK(ponko_game_run_headless(game, 1, setup, NULL, &world) == PONKO_OK);
    ponko_world_free(world);
    if (failed) return 1;
    puts("abi2_client: refused with a message");
    return 0;
}
