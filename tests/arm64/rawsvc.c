// tests/arm64/rawsvc.c (GitHub issue #264): a program's own XNU system calls, "svc #0x80" with the number in x16,
// as a Unity player's UnityFramework makes them (its helper: "mov x16, #0; svc #0x80", the indirect form, for __sysctl,
// stat64 and getpid). x86Sim took every svc #N for its own thunk N, so these ran whichever thunk had number 0x80 in the
// process (___open_dprotected_np in the player's, with the syscall number as the path) and the game never got its
// answers. XNU's convention: x16 > 0 a BSD call (0 the indirect form: number in x0, arguments from x1), x16 < 0 a Mach
// trap; a BSD call returns carry clear and the result in x0 (x1), or carry set, the errno in x0 and x1 = 0, errno
// untouched.
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
#include <errno.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/sysctl.h>
#include <sys/syscall.h>
#include <unistd.h>

int __shared_region_check_np(uint64_t *start);  // libsystem_kernel's syscall stub (no header)
const void *_dyld_get_shared_cache_range(size_t *length);  // mach-o/dyld_priv.h
static int bad;
#define CHECK(cond, ...) do { int ok_ = (cond); printf("%s ", ok_ ? "ok " : "BAD"); printf(__VA_ARGS__); printf("\n"); if (!ok_) bad++; } while (0)

struct res { uint64_t x0, x1; int carry; };

// UnityFramework's helper, the indirect form: x0 = number, x1-x7 = arguments.
__attribute__((noinline)) static struct res sys_indirect(uint64_t n, uint64_t a1, uint64_t a2, uint64_t a3, uint64_t a4,
                                                         uint64_t a5, uint64_t a6) {
    register uint64_t x0 __asm__("x0") = n, x1 __asm__("x1") = a1, x2 __asm__("x2") = a2, x3 __asm__("x3") = a3,
                      x4 __asm__("x4") = a4, x5 __asm__("x5") = a5, x6 __asm__("x6") = a6;
    uint64_t nzcv;
    __asm__ volatile("mov x16, #0\n\tsvc #0x80\n\tmrs %[f], nzcv"
                     : "+r"(x0), "+r"(x1), [f] "=r"(nzcv), "+r"(x2), "+r"(x3), "+r"(x4), "+r"(x5), "+r"(x6)
                     :
                     : "x7", "x16", "x17", "memory", "cc");
    return (struct res){x0, x1, (int)((nzcv >> 29) & 1)};
}
// the direct form: x16 = number (negative: a Mach trap)
__attribute__((noinline)) static struct res sys_direct(int64_t n, uint64_t a0, uint64_t a1, uint64_t a2, uint64_t a3,
                                                       uint64_t a4, uint64_t a5) {
    register uint64_t x0 __asm__("x0") = a0, x1 __asm__("x1") = a1, x2 __asm__("x2") = a2, x3 __asm__("x3") = a3,
                      x4 __asm__("x4") = a4, x5 __asm__("x5") = a5, x16 __asm__("x16") = (uint64_t)n;
    uint64_t nzcv;
    __asm__ volatile("svc #0x80\n\tmrs %[f], nzcv"
                     : "+r"(x0), "+r"(x1), [f] "=r"(nzcv), "+r"(x2), "+r"(x3), "+r"(x4), "+r"(x5), "+r"(x16)
                     :
                     : "x6", "x7", "x17", "memory", "cc");
    return (struct res){x0, x1, (int)((nzcv >> 29) & 1)};
}
// x9, x15 and d8 / d0 across a raw call: XNU leaves them alone
__attribute__((noinline)) static int keeps_registers(void) {
    uint64_t x9, x15, d0;
    __asm__ volatile("mov x9, #0x1234\n\tmovk x9, #0x5678, lsl #16\n\tmov x15, #0x4242\n\tfmov d0, x15\n\t"
                     "mov x16, #20\n\tsvc #0x80\n\tmov %[a], x9\n\tmov %[b], x15\n\tfmov %[c], d0"
                     : [a] "=r"(x9), [b] "=r"(x15), [c] "=r"(d0)
                     :
                     : "x0", "x1", "x9", "x15", "x16", "d0", "memory", "cc");
    return x9 == 0x56781234 && x15 == 0x4242 && d0 == 0x4242;
}

int main(void) {
    // getpid (20): indirect and direct
    struct res r = sys_indirect(SYS_getpid, 0, 0, 0, 0, 0, 0);
    CHECK(!r.carry && r.x0 == (uint64_t)getpid(), "indirect getpid: %llu carry %d (getpid() %d)", (unsigned long long)r.x0, r.carry, getpid());
    r = sys_direct(SYS_getpid, 0, 0, 0, 0, 0, 0);
    CHECK(!r.carry && r.x0 == (uint64_t)getpid(), "direct getpid: %llu carry %d", (unsigned long long)r.x0, r.carry);

    // __sysctl (202), indirect as Unity's: kern.ostype and hw.ncpu
    {
        int mib[2] = {CTL_KERN, KERN_OSTYPE};
        char buf[64] = {0};
        size_t len = sizeof buf;
        r = sys_indirect(SYS_sysctl, (uint64_t)mib, 2, (uint64_t)buf, (uint64_t)&len, 0, 0);
        CHECK(!r.carry && r.x0 == 0 && !strcmp(buf, "Darwin"), "indirect sysctl kern.ostype: \"%s\" len %zu x0 %llu carry %d", buf, len,
              (unsigned long long)r.x0, r.carry);
        int hw[2] = {CTL_HW, HW_NCPU}, n = 0, want = 0;
        size_t nl = sizeof n, wl = sizeof want;
        sysctl(hw, 2, &want, &wl, NULL, 0);
        r = sys_indirect(SYS_sysctl, (uint64_t)hw, 2, (uint64_t)&n, (uint64_t)&nl, 0, 0);
        CHECK(!r.carry && n == want && n > 0, "indirect sysctl hw.ncpu: %d (sysctl() %d)", n, want);
        int nomib[2] = {CTL_KERN, 0x7fff};
        errno = 1234;
        r = sys_indirect(SYS_sysctl, (uint64_t)nomib, 2, (uint64_t)&n, (uint64_t)&nl, 0, 0);
        CHECK(r.carry && r.x0 != 0 && errno == 1234, "indirect sysctl of no such name: carry %d errno %llu, errno variable %d", r.carry,
              (unsigned long long)r.x0, errno);
    }

    // stat64 (338): a real path, and a missing one (carry set, x0 = ENOENT, errno untouched)
    {
        struct stat a, b;
        memset(&a, 0, sizeof a);
        stat("/", &b);
        r = sys_indirect(SYS_stat64, (uint64_t)"/", (uint64_t)&a, 0, 0, 0, 0);
        CHECK(!r.carry && r.x0 == 0 && a.st_ino == b.st_ino && a.st_dev == b.st_dev && S_ISDIR(a.st_mode),
              "indirect stat64(\"/\"): x0 %llu carry %d ino %llu (stat() %llu)", (unsigned long long)r.x0, r.carry,
              (unsigned long long)a.st_ino, (unsigned long long)b.st_ino);
        errno = 1234;
        r = sys_indirect(SYS_stat64, (uint64_t)"/no/such/file/rawsvc", (uint64_t)&a, 0, 0, 0, 0);
        CHECK(r.carry && r.x0 == ENOENT && r.x1 == 0 && errno == 1234,
              "indirect stat64 of a missing path: carry %d x0 %llu (ENOENT %d) x1 %llu, errno variable %d", r.carry,
              (unsigned long long)r.x0, ENOENT, (unsigned long long)r.x1, errno);
    }

    // a number no kernel has: carry set, ENOSYS (XNU also raises SIGSYS, ignored here)
    signal(SIGSYS, SIG_IGN);
    r = sys_direct(590, 0, 0, 0, 0, 0, 0);
    CHECK(r.carry && r.x0 == ENOSYS, "direct syscall 590: carry %d x0 %llu (ENOSYS %d)", r.carry, (unsigned long long)r.x0, ENOSYS);

    // pipe (42): both descriptors in x0 / x1
    {
        r = sys_direct(SYS_pipe, 0, 0, 0, 0, 0, 0);
        int fa = (int)r.x0, fb = (int)r.x1;
        char c = 0;
        int ok = !r.carry && fa >= 0 && fb >= 0 && fa != fb && write(fb, "p", 1) == 1 && read(fa, &c, 1) == 1 && c == 'p';
        CHECK(ok, "direct pipe: carry %d fds %d %d, byte '%c'", r.carry, fa, fb, c ? c : '?');
        if (!r.carry) { close(fa); close(fb); }
    }

    // calls with a handler of their own go through it: mmap / munmap, sigprocmask
    {
        r = sys_direct(SYS_mmap, 0, 0x8000, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, (uint64_t)-1, 0);
        volatile char *p = (volatile char *)r.x0;
        int ok = !r.carry && r.x0 && r.x0 != (uint64_t)MAP_FAILED;
        if (ok) { p[0] = 1; p[0x7fff] = 2; ok = p[0] == 1 && p[0x7fff] == 2; }
        CHECK(ok, "direct mmap: %#llx carry %d", (unsigned long long)r.x0, r.carry);
        if (ok) {
            r = sys_direct(SYS_munmap, (uint64_t)p, 0x8000, 0, 0, 0, 0);
            CHECK(!r.carry && r.x0 == 0, "direct munmap: x0 %llu carry %d", (unsigned long long)r.x0, r.carry);
        }
        sigset_t want, got = 0;
        sigprocmask(SIG_BLOCK, NULL, &want);
        r = sys_direct(SYS_sigprocmask, SIG_BLOCK, 0, (uint64_t)&got, 0, 0, 0);
        CHECK(!r.carry && got == want, "direct sigprocmask: mask %#x (sigprocmask() %#x) carry %d", got, want, r.carry);
    }

    // Mach traps: task_self_trap (-28), mach_reply_port (-26), mach_absolute_time (-3, arm64's fast trap)
    {
        r = sys_direct(-28, 0, 0, 0, 0, 0, 0);
        CHECK((mach_port_t)r.x0 == mach_task_self(), "task_self_trap: %#x (mach_task_self() %#x)", (unsigned)r.x0, mach_task_self());
        r = sys_direct(-26, 0, 0, 0, 0, 0, 0);
        mach_port_t port = (mach_port_t)r.x0;
        mach_port_type_t type = 0;
        CHECK(port != MACH_PORT_NULL && mach_port_type(mach_task_self(), port, &type) == KERN_SUCCESS && (type & MACH_PORT_TYPE_RECEIVE),
              "mach_reply_port: %#x type %#x", port, type);
        if (port) mach_port_mod_refs(mach_task_self(), port, MACH_PORT_RIGHT_RECEIVE, -1);
        const uint64_t t0 = mach_absolute_time();
        r = sys_direct(-3, 0, 0, 0, 0, 0, 0);
        const uint64_t t1 = mach_absolute_time();
        CHECK(r.x0 >= t0 && r.x0 <= t1, "mach_absolute_time trap: %llu between %llu and %llu", (unsigned long long)r.x0,
              (unsigned long long)t0, (unsigned long long)t1);
        r = sys_direct(-120, 0, 0, 0, 0, 0, 0);
        CHECK(r.x0 == KERN_INVALID_ARGUMENT, "Mach trap -120 (none): %llu (KERN_INVALID_ARGUMENT %d)", (unsigned long long)r.x0, KERN_INVALID_ARGUMENT);
    }

    // shared_region_check_np (294), as Unity's helper calls it (#264): 0 and the base of a mapped dyld cache, as XNU
    // answers (a Mac: its own cache; x86Sim: the runtime's, the only one mapped); a bad pointer: EFAULT
    {
        uint64_t start = 0;
        size_t len = 0;
        const void *cache = _dyld_get_shared_cache_range(&len);
        r = sys_indirect(294, (uint64_t)&start, 0, 0, 0, 0, 0);
        CHECK(!r.carry && r.x0 == 0 && start && !memcmp((const void *)start, "dyld_v1", 7),
              "indirect shared_region_check_np: x0 %llu carry %d start %#llx (dyld_get_shared_cache_range %p)",
              (unsigned long long)r.x0, r.carry, (unsigned long long)start, cache);
        uint64_t again = 0;
        int rc = __shared_region_check_np(&again);
        CHECK(rc == 0 && again == start, "__shared_region_check_np(): %d start %#llx", rc, (unsigned long long)again);
        r = sys_direct(294, 8, 0, 0, 0, 0, 0);
        CHECK(r.carry && r.x0 == EFAULT, "direct shared_region_check_np(8): carry %d x0 %llu (EFAULT %d)", r.carry,
              (unsigned long long)r.x0, EFAULT);
    }

    CHECK(keeps_registers(), "x9, x15 and d0 kept across a raw call");
    printf("%d BAD\n", bad);
    return bad;
}
