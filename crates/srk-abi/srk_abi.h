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
 */
#ifndef SRK_ABI_H
#define SRK_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define SRK_ABI_MAJOR 1u
#define SRK_ABI_MINOR 0u

/* The exported symbols a module DLL must provide. */
#define SRK_QUERY_SYMBOL  "srk_module_query"
#define SRK_CREATE_SYMBOL "srk_module_create"

/* Permission bits: what a module may ask Core for. A permission the module
 * did not declare is refused by Core (the host function returns 0 / does
 * nothing, and Core logs the refusal once). */
#define SRK_PERM_SCREEN 1u /* present a frame, draw it on the phone display */
#define SRK_PERM_INPUT  2u /* read the keys held down right now */
#define SRK_PERM_TICK   4u /* be ticked while its app screen is up */
#define SRK_PERM_LOG    8u /* write lines to the log */
#define SRK_PERM_SOUND  16u /* the phone's audio: open, control, state */
#define SRK_PERM_ALL \
    (SRK_PERM_SCREEN | SRK_PERM_INPUT | SRK_PERM_TICK | SRK_PERM_LOG | SRK_PERM_SOUND)

/* sound_control ops. */
#define SRK_SOUND_PAUSE  0u
#define SRK_SOUND_RESUME 1u
#define SRK_SOUND_TOGGLE 2u
#define SRK_SOUND_STOP   3u
#define SRK_SOUND_CLOSE  4u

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
 * checks the permission it needs. sizeof == 128. */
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
} srk_host_api_v1;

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
 */

#ifdef __cplusplus
}
#endif

#endif /* SRK_ABI_H */
