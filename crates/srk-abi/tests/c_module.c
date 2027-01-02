/* A tiny SRK module written in C against srk_abi.h: the test in
 * tests/c_module.rs builds it, asks it what it is, creates it, calls it and
 * ticks it through the same ABI Core uses. `layout_ok()` is the header's
 * own check: if any size or offset here disagreed with the Rust structs in
 * src/lib.rs, srk_module_create would refuse the host. */
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "../srk_abi.h"

static int layout_ok(void) {
    return sizeof(srk_str) == 16
        && sizeof(srk_module_info) == 72
        && offsetof(srk_module_info, size) == 0
        && offsetof(srk_module_info, id) == 16
        && offsetof(srk_module_info, app) == 32
        && offsetof(srk_module_info, permissions) == 48
        && offsetof(srk_module_info, functions) == 56
        && offsetof(srk_module_info, function_count) == 64
        && sizeof(srk_host_api_v1) == 152
        && offsetof(srk_host_api_v1, ctx) == 16
        && offsetof(srk_host_api_v1, log) == 24
        && offsetof(srk_host_api_v1, present) == 32
        && offsetof(srk_host_api_v1, draw) == 40
        && offsetof(srk_host_api_v1, held_keys) == 48
        && offsetof(srk_host_api_v1, resolve_asset) == 56
        && offsetof(srk_host_api_v1, now) == 64
        && offsetof(srk_host_api_v1, paused) == 72
        && offsetof(srk_host_api_v1, frame_gen) == 80
        && offsetof(srk_host_api_v1, frame_uploaded) == 88
        && offsetof(srk_host_api_v1, active_app) == 96
        && offsetof(srk_host_api_v1, sound_open) == 104
        && offsetof(srk_host_api_v1, sound_control) == 112
        && offsetof(srk_host_api_v1, sound_state) == 120
        && offsetof(srk_host_api_v1, radio_station_add) == 128
        && offsetof(srk_host_api_v1, radio_station_remove) == 136
        && offsetof(srk_host_api_v1, radio_tile_set) == 144
        && sizeof(srk_game_api_v1) == 40
        && offsetof(srk_game_api_v1, ctx) == 16
        && offsetof(srk_game_api_v1, native) == 24
        && offsetof(srk_game_api_v1, native_hash) == 32
        && sizeof(srk_module_v1) == 48
        && offsetof(srk_module_v1, instance) == 16
        && offsetof(srk_module_v1, call) == 24
        && offsetof(srk_module_v1, tick) == 32
        && offsetof(srk_module_v1, destroy) == 40;
}

typedef struct cmod {
    const srk_host_api_v1 *host;
    const srk_game_api_v1 *game;
    uint32_t ticks;
    char reply[160];
} cmod;

static const srk_str CM_FUNCTIONS[] = {
    {"ping", 4},
    {"info", 4},
    {"present", 7},
    {"log", 3},
    {"keys", 4},
    {"native", 6},
};

static void cm_log(cmod *m, const char *text) {
    m->host->log(m->host->ctx, (const uint8_t *)text, strlen(text));
}

static int is(const uint8_t *data, size_t len, const char *name) {
    size_t n = strlen(name);
    return len == n && memcmp(data, name, n) == 0;
}

static const uint8_t *cm_call(void *instance, const uint8_t *func, size_t func_len,
                              const uint8_t *args, size_t args_len) {
    cmod *m = (cmod *)instance;
    const srk_host_api_v1 *h = m->host;
    (void)args;
    (void)args_len;
    if (is(func, func_len, "ping")) {
        cm_log(m, "ping from C");
        return (const uint8_t *)"{\"ok\":true}";
    }
    if (is(func, func_len, "info")) {
        const uint8_t *app = h->active_app(h->ctx);
        snprintf(m->reply, sizeof(m->reply),
                 "{\"now\":%.2f,\"paused\":%d,\"gen\":%llu,\"uploaded\":%llu,\"app\":\"%s\",\"ticks\":%u}",
                 h->now(h->ctx), (int)h->paused(h->ctx),
                 (unsigned long long)h->frame_gen(h->ctx),
                 (unsigned long long)h->frame_uploaded(h->ctx),
                 app ? (const char *)app : "", (unsigned)m->ticks);
        return (const uint8_t *)m->reply;
    }
    if (is(func, func_len, "present")) {
        static const uint8_t rgba[16] = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16};
        snprintf(m->reply, sizeof(m->reply), "%d",
                 (int)h->present(h->ctx, 2, 2, rgba, sizeof(rgba)));
        return (const uint8_t *)m->reply;
    }
    if (is(func, func_len, "log")) {
        cm_log(m, "logged from C");
        return (const uint8_t *)"";
    }
    if (is(func, func_len, "keys")) {
        uint32_t keys[8];
        uint32_t n = h->held_keys(h->ctx, keys, 8);
        size_t len = 0;
        for (uint32_t i = 0; i < n && len + 12 < sizeof(m->reply); i++) {
            len += (size_t)snprintf(m->reply + len, sizeof(m->reply) - len,
                                    i ? ",%u" : "%u", (unsigned)keys[i]);
        }
        m->reply[len] = 0;
        return (const uint8_t *)m->reply;
    }
    if (is(func, func_len, "native")) {
        const srk_game_api_v1 *g = m->game;
        if (!g || !g->native || !g->native_hash) {
            return (const uint8_t *)"{\"error\":\"no game table\"}";
        }
        static const uint8_t name[] = "PLAYER::GET_PLAYER_PED";
        uint64_t hash = g->native_hash(g->ctx, name, sizeof(name) - 1);
        uint64_t args[3] = {0x1111, 0x2222, 0x3333};
        uint64_t ret[SRK_NATIVE_MAX_RETURNS] = {9, 9, 9, 9};
        int32_t status = g->native(g->ctx, hash, args, 3, ret);
        snprintf(m->reply, sizeof(m->reply),
                 "{\"status\":%d,\"hash\":\"0x%016llX\",\"ret0\":%llu,\"ret1\":%llu,"
                 "\"ret2\":%llu,\"ret3\":%llu}",
                 (int)status, (unsigned long long)hash, (unsigned long long)ret[0],
                 (unsigned long long)ret[1], (unsigned long long)ret[2],
                 (unsigned long long)ret[3]);
        return (const uint8_t *)m->reply;
    }
    return (const uint8_t *)"";
}

static void cm_tick(void *instance, double dt) {
    cmod *m = (cmod *)instance;
    (void)dt;
    m->ticks++;
}

static void cm_destroy(void *instance) {
    cmod *m = (cmod *)instance;
    cm_log(m, "destroyed");
    free(m);
}

int32_t srk_module_query(srk_module_info *out) {
    srk_str id = {(const uint8_t *)"cmod", 4};
    srk_str app = {(const uint8_t *)"cmodapp", 7};
    if (!out) {
        return -1;
    }
    out->size = (uint32_t)sizeof(srk_module_info);
    out->abi_major = SRK_ABI_MAJOR;
    out->abi_minor = SRK_ABI_MINOR;
    out->id = id;
    out->app = app;
    out->permissions = SRK_PERM_SCREEN | SRK_PERM_INPUT | SRK_PERM_LOG | SRK_PERM_TICK |
                       SRK_PERM_NATIVE;
    out->functions = CM_FUNCTIONS;
    out->function_count = (uint32_t)(sizeof(CM_FUNCTIONS) / sizeof(CM_FUNCTIONS[0]));
    out->_pad = 0;
    return 0;
}

static srk_module_v1 *cm_create(const srk_host_api_v1 *host, const srk_game_api_v1 *game) {
    static srk_module_v1 api;
    cmod *m;
    if (!host || !layout_ok()) {
        return NULL;
    }
    if (host->size < sizeof(srk_host_api_v1) || host->abi_major != SRK_ABI_MAJOR) {
        return NULL;
    }
    if (game && (game->size < sizeof(srk_game_api_v1) || game->abi_major != SRK_ABI_MAJOR)) {
        return NULL;
    }
    m = (cmod *)calloc(1, sizeof(cmod));
    if (!m) {
        return NULL;
    }
    m->host = host;
    m->game = game;
    api.size = (uint32_t)sizeof(srk_module_v1);
    api.abi_major = SRK_ABI_MAJOR;
    api.abi_minor = SRK_ABI_MINOR;
    api.instance = m;
    api.call = cm_call;
    api.tick = cm_tick;
    api.destroy = cm_destroy;
    return &api;
}

srk_module_v1 *srk_module_create(const srk_host_api_v1 *host) {
    return cm_create(host, NULL);
}

srk_module_v1 *srk_module_create2(const srk_host_api_v1 *host, const srk_game_api_v1 *game) {
    return cm_create(host, game);
}
