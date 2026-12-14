#pragma once
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include <stdlib.h>
#include <stdio.h>
#include <errno.h>
#include <time.h>
#include <sys/stat.h>
#include <unistd.h>
#include <fcntl.h>
#include <TargetConditionals.h>
#include <Availability.h>
#include <mach/kern_return.h>
#include <mach/vm_prot.h>
#include <mach/vm_types.h>

#ifndef __BEGIN_DECLS
#ifdef __cplusplus
#define __BEGIN_DECLS extern "C" {
#define __END_DECLS }
#else
#define __BEGIN_DECLS
#define __END_DECLS
#endif
#endif

#ifndef __nullable
#define __nullable
#endif
#ifndef __nonnull
#define __nonnull
#endif
#ifndef __null_unspecified
#define __null_unspecified
#endif
#ifndef __counted_by
#define __counted_by(x)
#endif
#ifndef __sized_by
#define __sized_by(x)
#endif
#ifndef __ended_by
#define __ended_by(x)
#endif
#ifndef __unsafe_indexable
#define __unsafe_indexable
#endif
#ifndef __single
#define __single
#endif
#ifndef __bidi_indexable
#define __bidi_indexable
#endif
#ifndef __indexable
#define __indexable
#endif
#ifndef __unsafe_forge_bidi_indexable
#define __unsafe_forge_bidi_indexable(T, P, S) ((T)(P))
#endif
#ifndef __unsafe_forge_single
#define __unsafe_forge_single(T, P) ((T)(P))
#endif
#ifndef __CLOCK_UPTIME_RAW_DEFINED
#define __CLOCK_UPTIME_RAW_DEFINED
#ifndef CLOCK_UPTIME_RAW
#define CLOCK_UPTIME_RAW CLOCK_MONOTONIC
#endif
static inline uint64_t clock_gettime_nsec_np(clockid_t clk) {
    struct timespec ts;
    clock_gettime(clk, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ULL + (uint64_t)ts.tv_nsec;
}
#endif
#ifndef F_GETPATH
#define F_GETPATH 50
#endif
#ifndef MAP_RESILIENT_CODESIGN
#define MAP_RESILIENT_CODESIGN 0
#endif
#ifndef O_SHLOCK
#define O_SHLOCK 0
#endif
#ifndef O_EXLOCK
#define O_EXLOCK 0
#endif
static inline int mkpath_np(const char *path, mode_t omode) {
    char tmp[4096];
    size_t len = strlen(path);
    if (len >= sizeof(tmp)) return ENAMETOOLONG;
    memcpy(tmp, path, len + 1);
    for (char *p = tmp + 1; *p; p++) {
        if (*p == '/') {
            *p = 0;
            if (mkdir(tmp, omode) != 0 && errno != EEXIST) return errno;
            *p = '/';
        }
    }
    if (mkdir(tmp, omode) != 0 && errno != EEXIST) return errno;
    return 0;
}
#ifndef __has_builtin_strlcpy
static inline size_t x86sim_strlcpy(char *dst, const char *src, size_t size) {
    size_t srclen = strlen(src);
    if (size > 0) {
        size_t copy = srclen >= size ? size - 1 : srclen;
        memcpy(dst, src, copy);
        dst[copy] = 0;
    }
    return srclen;
}
static inline size_t x86sim_strlcat(char *dst, const char *src, size_t size) {
    size_t dlen = strnlen(dst, size);
    if (dlen == size) return size + strlen(src);
    return dlen + x86sim_strlcpy(dst + dlen, src, size - dlen);
}
#if !defined(__GLIBC__) || (__GLIBC__ < 2) || (__GLIBC__ == 2 && __GLIBC_MINOR__ < 38)
#define strlcpy x86sim_strlcpy
#define strlcat x86sim_strlcat
#endif
#endif


#ifndef __kernel_data_semantics
#define __kernel_data_semantics
#endif
#ifndef __kernel_ptr_semantics
#define __kernel_ptr_semantics
#endif
#ifndef __kernel_dual_semantics
#define __kernel_dual_semantics
#endif
typedef uint64_t user_addr_t;
typedef unsigned int task_port_t;
typedef char uuid_string_t[37];
typedef struct fsobj_id { uint32_t fid_objno; uint32_t fid_generation; } fsobj_id_t;
typedef struct dof_ioctl_data { uint64_t dofiod_count; } dof_ioctl_data_t;
#ifndef round_page
#define round_page(x) (((x) + 4095ULL) & ~4095ULL)
#endif
#ifndef trunc_page
#define trunc_page(x) ((x) & ~4095ULL)
#endif
#ifdef __cplusplus
#include <limits>
#include <optional>
#include <variant>
#include <vector>
#include <algorithm>
#include <numeric>
#include <cstring>
#endif


#include <arpa/inet.h>
#include <sys/statfs.h>
#ifndef MNT_NOWAIT
#define MNT_NOWAIT 2
#endif
static inline int fls(int x) { return x ? 32 - __builtin_clz((unsigned int)x) : 0; }
static inline int flsl(long x) { return x ? 64 - __builtin_clzl((unsigned long)x) : 0; }
static inline int flsll(long long x) { return x ? 64 - __builtin_clzll((unsigned long long)x) : 0; }
#ifdef __cplusplus
#include <memory>
#include <functional>
#endif


#include <dispatch/dispatch.h>
#ifndef N_COLD_FUNC
#define N_COLD_FUNC 0x0400
#endif
#ifndef AR_EFMT1
#define AR_EFMT1 "#1/"
#endif
#ifndef PLATFORM_FIRMWARE
#define PLATFORM_FIRMWARE 13
#endif
#ifndef PLATFORM_SEPOS
#define PLATFORM_SEPOS 14
#endif
#ifndef PLATFORM_MACOS_EXCLAVECORE
#define PLATFORM_MACOS_EXCLAVECORE 15
#endif
#ifndef PLATFORM_MACOS_EXCLAVEKIT
#define PLATFORM_MACOS_EXCLAVEKIT 16
#endif
#ifndef PLATFORM_IOS_EXCLAVECORE
#define PLATFORM_IOS_EXCLAVECORE 17
#endif
#ifndef PLATFORM_IOS_EXCLAVEKIT
#define PLATFORM_IOS_EXCLAVEKIT 18
#endif
#ifndef PLATFORM_TVOS_EXCLAVECORE
#define PLATFORM_TVOS_EXCLAVECORE 19
#endif
#ifndef PLATFORM_TVOS_EXCLAVEKIT
#define PLATFORM_TVOS_EXCLAVEKIT 20
#endif
#ifndef PLATFORM_WATCHOS_EXCLAVECORE
#define PLATFORM_WATCHOS_EXCLAVECORE 21
#endif
#ifndef PLATFORM_WATCHOS_EXCLAVEKIT
#define PLATFORM_WATCHOS_EXCLAVEKIT 22
#endif
#ifndef PLATFORM_VISIONOS_EXCLAVECORE
#define PLATFORM_VISIONOS_EXCLAVECORE 23
#endif
#ifndef PLATFORM_VISIONOS_EXCLAVEKIT
#define PLATFORM_VISIONOS_EXCLAVEKIT 24
#endif
#ifndef TOOL_LLD
#define TOOL_LLD 1017
#endif
#ifndef mach_vm_round_page
#define mach_vm_round_page(x) (((x) + 4095ULL) & ~4095ULL)
#endif
static inline kern_return_t mach_port_deallocate(unsigned int t, unsigned int p) { (void)t; (void)p; return KERN_SUCCESS; }
#include <stdarg.h>
__attribute__((noreturn)) static inline void abort_report_np(const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); vfprintf(stderr, fmt, ap); fputc(10, stderr); va_end(ap); abort();
}
#ifdef __BLOCKS__
static inline int x86sim_qsort_b_cmp(const void *a, const void *b, void *ctx) {
    int (^cmp)(const void*, const void*) = (int (^)(const void*, const void*))ctx;
    return cmp(a, b);
}
static inline void qsort_b(void *base, size_t nel, size_t width, int (^compar)(const void*, const void*)) {
    qsort_r(base, nel, width, x86sim_qsort_b_cmp, (void*)compar);
}
#endif


typedef unsigned int mach_port_name_t;
typedef mach_port_name_t *mach_port_name_array_t;
typedef void* dyld_kernel_image_info_array_t;
typedef void* dyld_kernel_process_info_t;
static inline int issetugid(void) { return 0; }
static inline unsigned int mach_thread_self(void) { return 0; }
static inline unsigned int task_self_trap(void) { return 0; }
static inline void OSMemoryBarrier(void) { __sync_synchronize(); }
static inline bool OSAtomicCompareAndSwapPtrBarrier(void *oldv, void *newv, void * volatile *theValue) {
    return __sync_bool_compare_and_swap(theValue, oldv, newv);
}
static inline int thread_switch(unsigned int a, int b, unsigned int c) { (void)a; (void)b; (void)c; return 0; }
static inline int proc_regionfilename(int pid, uint64_t addr, void *buf, uint32_t sz) { (void)pid; (void)addr; (void)buf; (void)sz; return 0; }
static inline kern_return_t mach_port_insert_right(unsigned int t, unsigned int n, unsigned int p, unsigned int pt) { (void)t; (void)n; (void)p; (void)pt; return KERN_SUCCESS; }
static inline kern_return_t mach_port_allocate(unsigned int t, unsigned int r, unsigned int *n) { (void)t; (void)r; if (n) *n = 0; return KERN_SUCCESS; }
static inline int mach_msg(void *m, int o, uint32_t s, uint32_t r, unsigned int n, uint32_t to, unsigned int np) { (void)m; (void)o; (void)s; (void)r; (void)n; (void)to; (void)np; return 0; }
static inline void abort_with_payload(uint32_t a, uint64_t b, void *c, uint32_t d, const char *e, uint64_t f) { (void)a; (void)b; (void)c; (void)d; (void)f; fprintf(stderr, "abort_with_payload: %s\n", e ? e : ""); abort(); }
static inline kern_return_t task_register_dyld_image_infos(unsigned int t, void *a, unsigned int c) { (void)t; (void)a; (void)c; return KERN_SUCCESS; }
static inline kern_return_t task_unregister_dyld_image_infos(unsigned int t, void *a, unsigned int c) { (void)t; (void)a; (void)c; return KERN_SUCCESS; }
static inline kern_return_t task_get_dyld_image_infos(unsigned int t, void *a, unsigned int *c) { (void)t; (void)a; (void)c; return KERN_SUCCESS; }
static inline kern_return_t task_register_dyld_shared_cache_image_info(unsigned int t, ...) { (void)t; return KERN_SUCCESS; }
static inline kern_return_t task_register_dyld_set_dyld_state(unsigned int t, uint8_t s) { (void)t; (void)s; return KERN_SUCCESS; }
static inline kern_return_t task_register_dyld_get_process_state(unsigned int t, void *s) { (void)t; (void)s; return KERN_SUCCESS; }
static inline kern_return_t task_info(unsigned int t, int f, void *out, unsigned int *cnt) { (void)t; (void)f; (void)out; (void)cnt; return KERN_FAILURE; }


#ifndef __offsetof
#define __offsetof(type, field) __builtin_offsetof(type, field)
#endif
static inline int kdebug_is_enabled(uint32_t code) { (void)code; return 0; }
static inline int kdebug_trace(uint32_t code, uint64_t a, uint64_t b, uint64_t c, uint64_t d) { (void)code; (void)a; (void)b; (void)c; (void)d; return 0; }
static inline uint64_t kdebug_trace_string(uint32_t code, uint64_t id, const char *str) { (void)code; (void)id; (void)str; return 0; }
static inline const char* _simple_getenv(const char* envp[], const char* var) {
    if (!envp || !var) return NULL;
    size_t n = strlen(var);
    for (const char **p = envp; *p; ++p) {
        if (strncmp(*p, var, n) == 0 && (*p)[n] == '=') return *p + n + 1;
    }
    return NULL;
}
static inline kern_return_t thread_info(unsigned int t, int f, void *out, unsigned int *cnt) { (void)t; (void)f; (void)out; (void)cnt; return KERN_FAILURE; }
static inline void mach_msg_destroy(void *m) { (void)m; }
static inline kern_return_t mach_port_construct(unsigned int t, void *o, uint64_t ctx, unsigned int *n) { (void)t; (void)o; (void)ctx; if (n) *n = 0; return KERN_SUCCESS; }
static inline kern_return_t mach_port_destruct(unsigned int t, unsigned int n, int d, uint64_t ctx) { (void)t; (void)n; (void)d; (void)ctx; return KERN_SUCCESS; }
static inline kern_return_t vm_copy(unsigned int t, vm_address_t src, vm_size_t sz, vm_address_t dst) { (void)t; memcpy((void*)dst, (const void*)src, sz); return KERN_SUCCESS; }
static inline ssize_t fsgetpath(char *buf, size_t sz, fsid_t *fsid, uint64_t objid) { (void)buf; (void)sz; (void)fsid; (void)objid; return -1; }
static inline int getattrlist(const char *path, void *al, void *buf, size_t sz, unsigned int opts) { (void)path; (void)al; (void)buf; (void)sz; (void)opts; return -1; }
static inline int getattrlistbulk(int fd, void *al, void *buf, size_t sz, uint64_t opts) { (void)fd; (void)al; (void)buf; (void)sz; (void)opts; return -1; }
static inline int getfsstat(void *buf, int bufsize, int flags) { (void)buf; (void)bufsize; (void)flags; return -1; }


#ifndef _GNU_SOURCE
#define _GNU_SOURCE 1
#endif
#include <dlfcn.h>
#include <malloc.h>
#include <os/lock_private.h>
typedef uint32_t mach_msg_size_t;
typedef int32_t mach_msg_option_t;
typedef uint32_t mach_msg_timeout_t;
typedef uint32_t mach_msg_type_number_t;
typedef struct {
    uint32_t msgh_bits;
    mach_msg_size_t msgh_size;
    unsigned int msgh_remote_port;
    unsigned int msgh_local_port;
    unsigned int msgh_voucher_port;
    int32_t msgh_id;
} mach_msg_header_t;
typedef struct task_dyld_info {
    mach_vm_address_t all_image_info_addr;
    mach_vm_size_t all_image_info_size;
    int32_t all_image_info_format;
} task_dyld_info_data_t;
#define MEMORY_OBJECT_NULL 0
#define VM_INHERIT_DEFAULT 1
#define TASK_DYLD_INFO 17
#define TASK_DYLD_INFO_COUNT ((mach_msg_type_number_t)(sizeof(task_dyld_info_data_t)/sizeof(natural_t)))
static inline int pthread_key_init_np(int key, void (*dtor)(void*)) { (void)key; (void)dtor; return 0; }
static inline int openbyid_np(fsid_t *fsid, fsobj_id_t *objid, int oflags) { (void)fsid; (void)objid; (void)oflags; return -1; }
static inline void *malloc_zone_from_ptr(const void *p) { (void)p; return NULL; }
static inline size_t malloc_size(const void *p) { return p ? malloc_usable_size((void*)p) : 0; }


typedef int *task_info_t;
typedef void* dispatch_data_t;
#ifndef PLATFORM_IOSMAC
#define PLATFORM_IOSMAC 6
#endif
#include <sys/mman.h>
#include <mach/mach_vm.h>
static inline kern_return_t mach_vm_map(vm_map_t target, mach_vm_address_t *addr, mach_vm_size_t size,
    mach_vm_offset_t mask, int flags, unsigned int obj, mach_vm_offset_t offset, int copy,
    vm_prot_t cur_prot, vm_prot_t max_prot, int inherit) {
    (void)target; (void)mask; (void)flags; (void)obj; (void)offset; (void)copy; (void)cur_prot; (void)max_prot; (void)inherit;
    void *p = mmap(NULL, (size_t)size, PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0);
    if (p == MAP_FAILED) return KERN_NO_SPACE;
    *addr = (mach_vm_address_t)p;
    return KERN_SUCCESS;
}
