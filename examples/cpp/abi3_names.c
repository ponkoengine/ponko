/* The calls ABI 3 renames, under both names (the guide's "The 1.0 C ABI",
 * "Renamed now"): the old name still links and does what the new one does.
 * Built with PONKO_WARN_DEPRECATED, so the header's marks are real compiler
 * attributes here; the warnings are silenced around the old calls only. */
#define PONKO_WARN_DEPRECATED
#include "ponko.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CHECK(x) do { if (!(x)) { fprintf(stderr, "failed line %d: %s\n", __LINE__, #x); abort(); } } while (0)

/* Field by field: the padding after `sensor` holds no value, so memcmp
   could see a difference where there is none. */
static int same_collider(const PonkoColliderEx *a, const PonkoColliderEx *b) {
    const PonkoCollider *x = &a->collider, *y = &b->collider;
    if (a->struct_size != b->struct_size || a->version != b->version) return 0;
    if (x->shape != y->shape || x->radius != y->radius || x->height != y->height) return 0;
    if (x->size.x != y->size.x || x->size.y != y->size.y) return 0;
    if (x->offset.x != y->offset.x || x->offset.y != y->offset.y) return 0;
    if (x->density != y->density || x->friction != y->friction) return 0;
    if (x->restitution != y->restitution || x->sensor != y->sensor) return 0;
    if (a->groups.memberships != b->groups.memberships || a->groups.filter != b->groups.filter) return 0;
    if (a->point_count != b->point_count) return 0;
    for (uint32_t i = 0; i < a->point_count && i < 8; i++)
        if (a->points[i].x != b->points[i].x || a->points[i].y != b->points[i].y) return 0;
    return 1;
}

#if defined(__GNUC__) || defined(__clang__)
#define OLD_NAME_BEGIN _Pragma("GCC diagnostic push") _Pragma("GCC diagnostic ignored \"-Wdeprecated-declarations\"")
#define OLD_NAME_END _Pragma("GCC diagnostic pop")
#elif defined(_MSC_VER)
#define OLD_NAME_BEGIN __pragma(warning(push)) __pragma(warning(disable : 4996))
#define OLD_NAME_END __pragma(warning(pop))
#else
#define OLD_NAME_BEGIN
#define OLD_NAME_END
#endif

static PonkoColliderEx empty_collider(void) {
    PonkoColliderEx c;
    memset(&c, 0, sizeof c);
    c.struct_size = sizeof c;
    c.version = PONKO_COLLIDER_EX_VERSION;
    return c;
}

int main(void) {
    /* ponko_get_collider_ex -> ponko_collider_ex: the same collider, field for field. */
    PonkoWorld* w = ponko_world_new();
    CHECK(w != NULL);
    uint32_t t2, collider;
    CHECK(ponko_transform_component(w, &t2) == PONKO_OK);
    CHECK(ponko_collider_component(w, &collider) == PONKO_OK);
    PonkoTransform2D at = {{1, 2}, 0, {1, 1}};
    PonkoCollider circle = ponko_collider_circle(2.5f);
    circle.sensor = true;
    PonkoValue values[] = {{t2, &at, sizeof at}, {collider, &circle, sizeof circle}};
    uint64_t e;
    CHECK(ponko_spawn(w, values, 2, &e) == PONKO_OK);
    PonkoColliderEx by_new = empty_collider(), by_old = empty_collider();
    CHECK(ponko_collider_ex(w, e, &by_new) == PONKO_OK);
    OLD_NAME_BEGIN
    PonkoStatus old_status = ponko_get_collider_ex(w, e, &by_old);
    OLD_NAME_END
    CHECK(old_status == PONKO_OK);
    CHECK(same_collider(&by_new, &by_old));
    CHECK(by_new.collider.sensor);
    /* Both refuse the same way: an entity without a collider. */
    uint64_t bare;
    CHECK(ponko_spawn(w, values, 1, &bare) == PONKO_OK);
    PonkoColliderEx none = empty_collider();
    PonkoStatus missing_new = ponko_collider_ex(w, bare, &none);
    OLD_NAME_BEGIN
    PonkoStatus missing_old = ponko_get_collider_ex(w, bare, &none);
    OLD_NAME_END
    CHECK(missing_new != PONKO_OK && missing_new == missing_old);
    CHECK(ponko_world_free(w) == PONKO_OK);

    /* ponko_gltf_scene_load -> ponko_ctx_load_gltf_scene, and
     * ponko_ctx_ui_push_screen -> ponko_ctx_ui_push_screen_with_mode: without
     * a context both names give the same status. */
    size_t len = 0;
    PonkoStatus load_new = ponko_ctx_load_gltf_scene(NULL, "missing.glb", NULL, 0, &len);
    PonkoStatus push_new = ponko_ctx_ui_push_screen_with_mode(NULL, PONKO_UI_SCREEN, 0, PONKO_UI_SCREEN_MODE_MODAL);
    OLD_NAME_BEGIN
    PonkoStatus load_old = ponko_gltf_scene_load(NULL, "missing.glb", NULL, 0, &len);
    PonkoStatus push_old = ponko_ctx_ui_push_screen(NULL, PONKO_UI_SCREEN, 0, true);
    OLD_NAME_END
    CHECK(load_new != PONKO_OK && load_new == load_old);
    CHECK(push_new != PONKO_OK && push_new == push_old);

    printf("abi3 names: ok\n");
    return 0;
}
