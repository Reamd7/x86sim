#pragma once
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct os_unfair_lock_s {
    pthread_mutex_t _m;
} os_unfair_lock, *os_unfair_lock_t;
#define OS_UNFAIR_LOCK_INIT { PTHREAD_MUTEX_INITIALIZER }
static inline void os_unfair_lock_lock(os_unfair_lock_t l) { pthread_mutex_lock(&l->_m); }
static inline bool os_unfair_lock_trylock(os_unfair_lock_t l) { return pthread_mutex_trylock(&l->_m) == 0; }
static inline void os_unfair_lock_unlock(os_unfair_lock_t l) { pthread_mutex_unlock(&l->_m); }
static inline void os_unfair_lock_assert_owner(const os_unfair_lock_t l) { (void)l; }
static inline void os_unfair_lock_assert_not_owner(const os_unfair_lock_t l) { (void)l; }
#ifdef __cplusplus
}
#endif
