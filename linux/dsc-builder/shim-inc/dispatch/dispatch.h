#pragma once
#include <stddef.h>
#include <stdint.h>
#include <pthread.h>
#include <Block.h>
#ifdef __cplusplus
#include <thread>
#include <vector>
#include <atomic>
#endif
typedef void* dispatch_queue_t;
typedef void* dispatch_queue_attr_t;
typedef void* dispatch_group_t;
typedef void* dispatch_semaphore_t;
typedef void* dispatch_object_t;
typedef long dispatch_once_t;
#define DISPATCH_QUEUE_SERIAL NULL
#define DISPATCH_QUEUE_CONCURRENT ((void*)1)
#define DISPATCH_APPLY_AUTO ((void*)2)
#define DISPATCH_QUEUE_PRIORITY_DEFAULT 0
#define DISPATCH_TIME_FOREVER (~0ULL)
static inline dispatch_queue_t dispatch_queue_create(const char* l, dispatch_queue_attr_t a) { (void)l; return a; }
static inline dispatch_queue_t dispatch_get_global_queue(long p, unsigned long f) { (void)p; (void)f; return DISPATCH_QUEUE_CONCURRENT; }
static inline void dispatch_release(dispatch_object_t o) { (void)o; }
static inline void dispatch_retain(dispatch_object_t o) { (void)o; }
// Blocks run on the calling thread, but dispatch_apply's workers are real threads: a serial queue (DISPATCH_QUEUE_SERIAL)
// still excludes them from each other (Diagnostics::warning appends to a shared set through one from every worker), and
// a once block runs once. Both locks are recursive (one process-wide each, defined in linux_support.cpp).
#ifdef __cplusplus
extern "C" {
#endif
extern pthread_mutex_t x86sim_dispatch_serial_lock, x86sim_dispatch_once_lock;
#ifdef __cplusplus
}
#endif
static inline void x86sim_dispatch_run(dispatch_queue_t q, void (^block)(void)) {
    if (q != DISPATCH_QUEUE_SERIAL) { block(); return; }
    pthread_mutex_lock(&x86sim_dispatch_serial_lock);
    block();
    pthread_mutex_unlock(&x86sim_dispatch_serial_lock);
}
static inline void dispatch_sync(dispatch_queue_t q, void (^block)(void)) { x86sim_dispatch_run(q, block); }
static inline void dispatch_async(dispatch_queue_t q, void (^block)(void)) { x86sim_dispatch_run(q, block); }
static inline void dispatch_barrier_sync(dispatch_queue_t q, void (^block)(void)) {
    (void)q;
    pthread_mutex_lock(&x86sim_dispatch_serial_lock);
    block();
    pthread_mutex_unlock(&x86sim_dispatch_serial_lock);
}
static inline void dispatch_once(dispatch_once_t *p, void (^block)(void)) {
    if (__atomic_load_n(p, __ATOMIC_ACQUIRE)) return;
    pthread_mutex_lock(&x86sim_dispatch_once_lock);
    if (!__atomic_load_n(p, __ATOMIC_RELAXED)) { block(); __atomic_store_n(p, 1, __ATOMIC_RELEASE); }
    pthread_mutex_unlock(&x86sim_dispatch_once_lock);
}
static inline void dispatch_apply(size_t iterations, dispatch_queue_t queue, void (^block)(size_t)) {
    if (iterations == 0) return;
#ifdef __cplusplus
    if (queue != DISPATCH_QUEUE_SERIAL && iterations > 1) {
        unsigned nthreads = std::thread::hardware_concurrency();
        if (nthreads > 8) nthreads = 8;
        if (nthreads > iterations) nthreads = (unsigned)iterations;
        if (nthreads > 1) {
            std::atomic<size_t> next{0};
            std::vector<std::thread> threads;
            threads.reserve(nthreads);
            for (unsigned t = 0; t < nthreads; ++t) {
                threads.emplace_back([&]() {
                    for (;;) {
                        size_t i = next.fetch_add(1, std::memory_order_relaxed);
                        if (i >= iterations) break;
                        block(i);
                    }
                });
            }
            for (auto& th : threads) th.join();
            return;
        }
    }
#endif
    for (size_t i = 0; i < iterations; ++i) block(i);
}
static inline void dispatch_apply_f(size_t iterations, dispatch_queue_t queue, void *ctx, void (*work)(void*, size_t)) {
    (void)queue;
    for (size_t i = 0; i < iterations; ++i) work(ctx, i);
}
