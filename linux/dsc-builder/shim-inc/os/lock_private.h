#pragma once
#include <os/lock.h>
typedef uint32_t os_unfair_lock_options_t;
#define OS_UNFAIR_LOCK_NONE 0x00000000
#define OS_UNFAIR_LOCK_DATA_SYNCHRONIZATION 0x00010000
#define OS_UNFAIR_LOCK_ADAPTIVE_SPIN 0x00040000
typedef struct os_unfair_recursive_lock_s {
    os_unfair_lock ourl_lock;
    uint32_t ourl_count;
} os_unfair_recursive_lock, *os_unfair_recursive_lock_t;
#define OS_UNFAIR_RECURSIVE_LOCK_INIT { OS_UNFAIR_LOCK_INIT, 0 }
static inline void os_unfair_lock_lock_with_options(os_unfair_lock_t l, os_unfair_lock_options_t opts) { (void)opts; os_unfair_lock_lock(l); }
static inline void os_unfair_recursive_lock_lock_with_options(os_unfair_recursive_lock_t l, os_unfair_lock_options_t o) { (void)o; os_unfair_lock_lock(&l->ourl_lock); }
static inline void os_unfair_recursive_lock_unlock(os_unfair_recursive_lock_t l) { os_unfair_lock_unlock(&l->ourl_lock); }
static inline bool os_unfair_recursive_lock_trylock(os_unfair_recursive_lock_t l) { return os_unfair_lock_trylock(&l->ourl_lock); }
static inline bool os_unfair_recursive_lock_owned(os_unfair_recursive_lock_t l) { (void)l; return true; }
