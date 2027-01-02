/* The C ABI between Shrike Core and SRK module DLLs.
 *
 * This header is the C / C++ spelling of the Rust definitions in
 * `crates/srk-abi/src/lib.rs`: a module written in C or C++ includes this
 * file and exports two symbols (see the bottom). Both sides are checked
 * against each other: `tests/c_module.c` is a tiny module written against
 * this header, built and driven from Rust (`tests/c_module.rs`), and it
 * refuses to start if any size or offset below disagrees with the Rust
 * structs.
 *
 * Strings are UTF-8 with an explicit length (srk_str), not NUL-terminated.
 * The strings Core hands back (resolve_asset, active_app, the reply of call)
 * ARE NUL-terminated and stay valid until the next call of the same function.
 *
 * A module is loaded by Core from <package>/modules/<id>/ together with its
 * srk.json manifest; see modules/README.md.
 *
 * A module runs on Core's tick thread, inside the game's process. Every
 * exported function must catch its own panics: an unwind across this ABI
 * aborts the whole game. Core guards its side of every entry (catch_unwind,
 * a per-call time limit, a watchdog for calls that never return) and
 * disables a module that panics or overruns, but a hard fault inside a
 * module (bad pointer, wrong native argument) still takes the process down.
 */
#ifndef SRK_ABI_H
#define SRK_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define SRK_ABI_MAJOR 1u
/* 1.1: the game table is the game's native surface only (native / native_hash),
 * behind the native permission.
 * 1.2: the host table appends the game UI radio slots (radio_station_add /
 * radio_station_remove / radio_tile_set, behind the ui permission). */
#define SRK_ABI_MINOR 2u

/* The exported symbols a module DLL must provide. */
#define SRK_QUERY_SYMBOL  "srk_module_query"
#define SRK_CREATE_SYMBOL "srk_module_create"
/* Optional second create symbol: a module that wants game operations exports
 * srk_module_create2(host, game); Core calls it instead of srk_module_create.
 * game may be NULL (no game access). */
#define SRK_CREATE2_SYMBOL "srk_module_create2"

/* Permission bits: what a module may ask Core for. A permission the module
 * did not declare is refused by Core (the host function returns 0 / does
 * nothing, and Core logs the refusal once). */
#define SRK_PERM_SCREEN 1u /* present a frame, draw it on the phone display */
#define SRK_PERM_INPUT  2u /* read the keys held down right now */
#define SRK_PERM_TICK   4u /* be ticked while its app screen is up */
#define SRK_PERM_LOG    8u /* write lines to the log */
#define SRK_PERM_SOUND  16u /* the phone's audio: open, control, state */
#define SRK_PERM_NATIVE 32u /* any game native the loaded build has (srk_game_api_v1) */
#define SRK_PERM_UI     64u /* the game's own UI: radio station list / wheel */
#define SRK_PERM_ALL \
    (SRK_PERM_SCREEN | SRK_PERM_INPUT | SRK_PERM_TICK | SRK_PERM_LOG | SRK_PERM_SOUND | \
     SRK_PERM_NATIVE | SRK_PERM_UI)

/* One native call: up to 32 argument slots, 4 return slots. */
#define SRK_NATIVE_MAX_ARGS    32u
#define SRK_NATIVE_MAX_RETURNS 4u

/* native() results. */
#define SRK_NATIVE_OK          0
#define SRK_NATIVE_INVALID     1 /* hash 0, argc > 32, or NULL args with argc > 0 */
#define SRK_NATIVE_REFUSED     2 /* the module did not declare the native permission */
#define SRK_NATIVE_UNAVAILABLE 3 /* no game access, no native bridge, or not on the script thread */
#define SRK_NATIVE_NOT_FOUND   4 /* the loaded build has no native with this hash */
#define SRK_NATIVE_FAILED      5 /* the game's call failed */

/* sound_control ops. */
#define SRK_SOUND_PAUSE  0u
#define SRK_SOUND_RESUME 1u
#define SRK_SOUND_TOGGLE 2u
#define SRK_SOUND_STOP   3u
#define SRK_SOUND_CLOSE  4u

/* radio_* results. */
#define SRK_UI_OK          0
#define SRK_UI_REFUSED     1 /* the module did not declare the ui permission */
#define SRK_UI_UNAVAILABLE 2 /* the host has no game UI bridge */
#define SRK_UI_FAILED      3 /* the game UI side refused or failed the call */

/* A UTF-8 string view (not NUL-terminated). */
typedef struct srk_str {
    const uint8_t *data;
    size_t len;
} srk_str;

/* What a module declares before Core creates it (srk_module_query).
 * sizeof == 72. */
typedef struct srk_module_info {
    uint32_t size;      /* sizeof(srk_module_info) */
    uint32_t abi_major;
    uint32_t abi_minor;
    srk_str id;         /* "shrike.srk.<id>", the folder name */
    srk_str app;        /* the phone app whose screen owns its ticks */
    uint32_t permissions; /* SRK_PERM_* bits */
    const srk_str *functions; /* the functions exposed under shrike.srk.<id> */
    uint32_t function_count;
    uint32_t _pad;
} srk_module_info;

/* The services Core gives a module (srk_module_create). Every function
 * checks the permission it needs. sizeof == 152. */
typedef struct srk_host_api_v1 {
    uint32_t size;      /* sizeof(srk_host_api_v1) */
    uint32_t abi_major;
    uint32_t abi_minor;
    void *ctx;          /* opaque: pass it back to every function below */

    /* log permission */
    void (*log)(void *ctx, const uint8_t *msg, size_t len);

    /* screen permission */
    int32_t (*present)(void *ctx, uint32_t w, uint32_t h, const uint8_t *rgba, size_t len);
    int32_t (*draw)(void *ctx, float x, float y, float w, float h, float alpha);

    /* input permission: Win32 VK codes, ascending; returns how many written */
    uint32_t (*held_keys)(void *ctx, uint32_t *out, uint32_t cap);

    /* any permission: NUL-terminated UTF-8, valid until the next call */
    const uint8_t *(*resolve_asset)(void *ctx, const uint8_t *file, size_t file_len);
    double (*now)(void *ctx);
    int32_t (*paused)(void *ctx);
    uint64_t (*frame_gen)(void *ctx);
    uint64_t (*frame_uploaded)(void *ctx);
    const uint8_t *(*active_app)(void *ctx);

    /* sound permission */
    double (*sound_open)(void *ctx, const uint8_t *id, size_t id_len,
                         const uint8_t *file, size_t file_len);
    int32_t (*sound_control)(void *ctx, uint32_t op);
    void (*sound_state)(void *ctx, int32_t *playing, double *position, double *duration);

    /* ui permission: the game's radio station list and wheel. Returns
     * SRK_UI_OK or a SRK_UI_* code; label is UTF-8, icon_key 0 for none. */
    int32_t (*radio_station_add)(void *ctx, const uint8_t *label, size_t label_len,
                                 uint64_t icon_key, uint32_t *out_id);
    int32_t (*radio_station_remove)(void *ctx, uint32_t id);
    int32_t (*radio_tile_set)(void *ctx, uint32_t id, uint64_t icon_key);
} srk_host_api_v1;

/* The game's native surface: the only thing Core gives a module that declares
 * the native permission (srk_module_create2). Core knows nothing about what a
 * module does with the game: the module calls the game's own natives itself,
 * by hash. ctx is the same call context as the host table's. The table only
 * ever grows by appending. sizeof == 40. */
typedef struct srk_game_api_v1 {
    uint32_t size;      /* sizeof(srk_game_api_v1) */
    uint32_t abi_major;
    uint32_t abi_minor;
    void *ctx;          /* opaque: pass it back to every function below */

    /* native permission. Call the game native `hash` on the game's script
     * thread. args[0..argc] and returns[0..SRK_NATIVE_MAX_RETURNS] are 64-bit
     * slots: u64 / i64 / u32 / i32 / bool / f32 (bits in the low 32) take one
     * slot, a 16-byte entity handle (lo, hi) and a Vec3 (bits(x) | bits(y)<<32,
     * bits(z)) two, a pointer to module-owned memory one. `returns` is zeroed
     * first and may be NULL. Returns SRK_NATIVE_OK or a SRK_NATIVE_* error. */
    int32_t (*native)(void *ctx, uint64_t hash, const uint64_t *args, uint32_t argc,
                      uint64_t *returns);
    /* native permission. The hash of the native called `name` in the loaded
     * build's native map ("PLAYER::GET_PLAYER_PED", exact spelling); 0 when
     * the build has no such native. */
    uint64_t (*native_hash)(void *ctx, const uint8_t *name, size_t name_len);
} srk_game_api_v1;


/* What Core gets from srk_module_create. Owned by the module (static or
 * heap, freed by destroy); the strings in it stay valid while the module is
 * loaded. sizeof == 48. */
typedef struct srk_module_v1 {
    uint32_t size;      /* sizeof(srk_module_v1) */
    uint32_t abi_major;
    uint32_t abi_minor;
    void *instance;     /* passed back to call / tick / destroy */

    /* One JavaScript call: args is a JSON array, the result a JSON value
     * (NUL-terminated, valid until the next call) or "" for none. */
    const uint8_t *(*call)(void *instance, const uint8_t *func, size_t func_len,
                           const uint8_t *args, size_t args_len);
    /* Per tick, while the module's app screen is up (tick permission). */
    void (*tick)(void *instance, double dt);
    /* Free the instance (the module is about to be unloaded). */
    void (*destroy)(void *instance);
} srk_module_v1;

typedef int32_t (*srk_query_fn)(srk_module_info *out);
typedef srk_module_v1 *(*srk_create_fn)(const srk_host_api_v1 *host);
typedef srk_module_v1 *(*srk_create2_fn)(const srk_host_api_v1 *host,
                                         const srk_game_api_v1 *game);

/* A module exports exactly these two symbols:
 *
 *   #ifdef _WIN32
 *   #define SRK_EXPORT __declspec(dllexport)
 *   #else
 *   #define SRK_EXPORT __attribute__((visibility("default")))
 *   #endif
 *
 *   SRK_EXPORT int32_t srk_module_query(srk_module_info *out);   // 0 on success
 *   SRK_EXPORT srk_module_v1 *srk_module_create(const srk_host_api_v1 *host);
 *   // optional: with the game table (game may be NULL)
 *   SRK_EXPORT srk_module_v1 *srk_module_create2(const srk_host_api_v1 *host,
 *                                                const srk_game_api_v1 *game);
 */

#ifdef __cplusplus
}
#endif

#endif /* SRK_ABI_H */
