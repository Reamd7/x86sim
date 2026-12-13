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
static inline void dispatch_sync(dispatch_queue_t q, void (^block)(void)) { (void)q; block(); }
static inline void dispatch_async(dispatch_queue_t q, void (^block)(void)) { (void)q; block(); }
static inline void dispatch_barrier_sync(dispatch_queue_t q, void (^block)(void)) { (void)q; block(); }
static inline void dispatch_once(dispatch_once_t *p, void (^block)(void)) {
    if (!__atomic_load_n(p, __ATOMIC_ACQUIRE)) { block(); __atomic_store_n(p, 1, __ATOMIC_RELEASE); }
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
