// tests/arm64/kparity.c: kernel answers Darling gave as xnu-7195 or not at all, against xnu-12377 (macOS 26, the
// kernel Apple's simulator runs on):
//   EVFILT_PROC NOTE_EXIT with NOTE_EXITSTATUS: fflags has NOTE_EXITSTATUS and data the child's wait status (exit(3):
//   0x300; killed by SIGUSR2: 31, Darwin's number, 12 on Linux); without NOTE_EXITSTATUS, data 0 (Darling sent 0
//   either way)
//   task_set_special_port with a send right to a port whose receive right is immovable: KERN_SUCCESS, and
//   task_get_special_port returns it (xnu-7195 refused it with KERN_INVALID_RIGHT)
//   ffsctl(FSIOC_FD_ONLY_OPEN_ONCE): 0 for the file's only open, also with a dup() of it; EBUSY with a second open
//   of the file; fsctl() with it: EINVAL (Darling: ENOTTY for both)
//   proc_pid_rusage of an exited, unreaped child: times in mach time units (ri_user_time of ~0.3 s of CPU),
//   ri_proc_start_abstime not after now, ri_proc_exit_abstime set (Darling: nanoseconds, /proc's boot clock, 0)
//   a pipe's EV_DISPATCH2 | EV_VANISHED knote, disabled, outlives a close() of the pipe until its EV_DELETE, which
//   succeeds (libkqueue deleted it at close: ENOENT, libdispatch's "kevent delete" BUG line); and an EV_ADD of the
//   same udata on the number's next file watches that file
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: tests/arm64/run.sh kparity.sim
#include <errno.h>
#include <fcntl.h>
#include <libproc.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/event.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

extern int fsctl(const char* path, unsigned long request, void* data, unsigned int options);
extern int ffsctl(int fd, unsigned long request, void* data, unsigned int options);
#define FSIOC_FD_ONLY_OPEN_ONCE 0xc0044115ul // _IOWR('A', 21, uint32_t)

static int bad;
#define CHECK(ok, ...) do { printf("%s ", (ok) ? "ok " : "BAD"); printf(__VA_ARGS__); printf("\n"); if (!(ok)) bad++; } while (0)

// forks a child that ends with exit(3), or by the parent's SIGUSR2, once the parent watches it with `fflags`;
// returns the exit event
static struct kevent watch_exit(unsigned fflags, int by_signal) {
    int go[2];
    pipe(go);
    pid_t pid = fork();
    if (pid == 0) {
        char c;
        read(go[0], &c, 1);
        if (by_signal)
            for (;;)
                pause();
        _exit(3);
    }
    int kq = kqueue();
    struct kevent ev;
    EV_SET(&ev, pid, EVFILT_PROC, EV_ADD, fflags, 0, NULL);
    kevent(kq, &ev, 1, NULL, 0, NULL);
    write(go[1], "x", 1);
    if (by_signal)
        kill(pid, SIGUSR2);
    struct timespec timeout = {10, 0};
    struct kevent out = {0};
    if (kevent(kq, NULL, 0, &out, 1, &timeout) != 1) {
        out.fflags = 0;
        kill(pid, SIGKILL);
    }
    int status;
    waitpid(pid, &status, 0);
    close(kq);
    close(go[0]);
    close(go[1]);
    return out;
}

int main(void) {
    struct kevent ev = watch_exit(NOTE_EXIT | NOTE_EXITSTATUS, 0);
    CHECK(ev.fflags == (NOTE_EXIT | NOTE_EXITSTATUS) && ev.data == 0x300,
        "exit(3) with NOTE_EXITSTATUS: fflags 0x%x data 0x%lx (want 0x%x 0x300)", ev.fflags, (long)ev.data,
        NOTE_EXIT | NOTE_EXITSTATUS);
    ev = watch_exit(NOTE_EXIT | NOTE_EXITSTATUS, 1);
    CHECK(ev.fflags == (NOTE_EXIT | NOTE_EXITSTATUS) && ev.data == SIGUSR2,
        "SIGUSR2 with NOTE_EXITSTATUS: fflags 0x%x data 0x%lx (want 0x%x 0x%x)", ev.fflags, (long)ev.data,
        NOTE_EXIT | NOTE_EXITSTATUS, SIGUSR2);
    ev = watch_exit(NOTE_EXIT, 0);
    CHECK(ev.fflags == NOTE_EXIT && ev.data == 0, "exit(3) without NOTE_EXITSTATUS: fflags 0x%x data 0x%lx (want 0x%x 0)",
        ev.fflags, (long)ev.data, NOTE_EXIT);

    mach_port_t original = MACH_PORT_NULL, port = MACH_PORT_NULL, got = MACH_PORT_NULL;
    task_get_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, &original);
    // a guarded port with an immovable receive right (the guard is what makes it immovable on xnu-7195)
    mach_port_options_t options = {.flags = MPO_CONTEXT_AS_GUARD | MPO_IMMOVABLE_RECEIVE | MPO_INSERT_SEND_RIGHT};
    kern_return_t kr = mach_port_construct(mach_task_self(), &options, (mach_port_context_t)&options, &port);
    CHECK(kr == KERN_SUCCESS, "mach_port_construct(MPO_CONTEXT_AS_GUARD | MPO_IMMOVABLE_RECEIVE): %d", kr);
    kr = task_set_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, port);
    CHECK(kr == KERN_SUCCESS, "task_set_special_port with an immovable receive right's send right: %d (want 0)", kr);
    task_get_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, &got);
    CHECK(kr != KERN_SUCCESS || got == port, "task_get_special_port returns it: 0x%x (set 0x%x)", got, port);
    task_set_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, original);

    char path[] = "/tmp/kparity.XXXXXX";
    int fd = mkstemp(path);
    unsigned value = 0;
    errno = 0;
    int r = ffsctl(fd, FSIOC_FD_ONLY_OPEN_ONCE, &value, 0);
    CHECK(r == 0, "ffsctl(FSIOC_FD_ONLY_OPEN_ONCE), the only open: %d errno %d (want 0)", r, errno);
    int dupped = dup(fd);
    errno = 0;
    r = ffsctl(fd, FSIOC_FD_ONLY_OPEN_ONCE, &value, 0);
    CHECK(r == 0, "the same with a dup() of it: %d errno %d (want 0)", r, errno);
    close(dupped);
    int second = open(path, O_RDONLY);
    errno = 0;
    r = ffsctl(fd, FSIOC_FD_ONLY_OPEN_ONCE, &value, 0);
    CHECK(r == -1 && errno == EBUSY, "with a second open: %d errno %d (want -1 EBUSY)", r, errno);
    close(second);
    errno = 0;
    r = fsctl(path, FSIOC_FD_ONLY_OPEN_ONCE, &value, 0);
    CHECK(r == -1 && errno == EINVAL, "fsctl(FSIOC_FD_ONLY_OPEN_ONCE): %d errno %d (want -1 EINVAL)", r, errno);
    close(fd);
    unlink(path);

    // an exited child that burnt ~0.3 s of CPU, before it is reaped
    int go[2];
    pipe(go);
    pid_t pid = fork();
    if (pid == 0) {
        char c;
        read(go[0], &c, 1);
        struct rusage ru;
        do
            getrusage(RUSAGE_SELF, &ru);
        while (ru.ru_utime.tv_sec * 1000000 + ru.ru_utime.tv_usec < 300000);
        _exit(0);
    }
    int kq = kqueue();
    EV_SET(&ev, pid, EVFILT_PROC, EV_ADD, NOTE_EXIT, 0, NULL);
    kevent(kq, &ev, 1, NULL, 0, NULL);
    write(go[1], "x", 1);
    struct timespec timeout = {20, 0};
    kevent(kq, NULL, 0, &ev, 1, &timeout);
    struct rusage_info_v4 ri = {0};
    r = proc_pid_rusage(pid, RUSAGE_INFO_V4, (rusage_info_t*)&ri);
    uint64_t now = mach_absolute_time();
    mach_timebase_info_data_t tb;
    mach_timebase_info(&tb);
    double user_s = (double)ri.ri_user_time * tb.numer / tb.denom / 1e9;
    CHECK(r == 0 && user_s > 0.2 && user_s < 3, "proc_pid_rusage ri_user_time of ~0.3 s of CPU: %d, %.3f s (in mach time)",
        r, user_s);
    CHECK(ri.ri_proc_start_abstime != 0 && ri.ri_proc_start_abstime <= now,
        "ri_proc_start_abstime %llu not after now %llu", ri.ri_proc_start_abstime, now);
    CHECK(ri.ri_proc_exit_abstime >= ri.ri_proc_start_abstime && ri.ri_proc_exit_abstime <= now &&
            (ri.ri_proc_exit_abstime - ri.ri_proc_start_abstime) * tb.numer / tb.denom < 20000000000ull,
        "an exited child's ri_proc_exit_abstime %llu (start %llu, now %llu)", ri.ri_proc_exit_abstime,
        ri.ri_proc_start_abstime, now);
    int status;
    waitpid(pid, &status, 0);
    close(go[0]);
    close(go[1]);

    // libdispatch's read source: EV_DISPATCH2 | EV_VANISHED, disabled, the descriptor closed, then its EV_DELETE
    int p[2];
    pipe(p);
    struct kevent64_s k, out;
    EV_SET64(&k, p[0], EVFILT_READ, EV_ADD | EV_DISPATCH | EV_UDATA_SPECIFIC | EV_VANISHED, 0, 0, 0x1234, 0, 0);
    errno = 0;
    r = kevent64(kq, &k, 1, NULL, 0, 0, NULL);
    CHECK(r == 0, "EV_ADD | EV_DISPATCH2 | EV_VANISHED of a pipe: %d errno %d", r, errno);
    EV_SET64(&k, p[0], EVFILT_READ, EV_DISABLE | EV_UDATA_SPECIFIC, 0, 0, 0x1234, 0, 0);
    kevent64(kq, &k, 1, NULL, 0, 0, NULL);
    int closed = p[0];
    close(p[0]);
    close(p[1]);
    EV_SET64(&k, closed, EVFILT_READ, EV_DELETE | EV_ENABLE | EV_UDATA_SPECIFIC | EV_RECEIPT, 0, 0, 0x1234, 0, 0);
    out = (struct kevent64_s){0};
    r = kevent64(kq, &k, 1, &out, 1, 0, NULL);
    CHECK(r == 1 && (out.flags & EV_ERROR) && out.data == 0,
        "its EV_DELETE after close(): %d, flags 0x%x data %lld (want EV_ERROR, 0)", r, out.flags, (long long)out.data);
    // the same udata on the next file given that number
    pipe(p);
    if (p[0] == closed) {
        EV_SET64(&k, p[0], EVFILT_READ, EV_ADD | EV_DISPATCH | EV_UDATA_SPECIFIC | EV_VANISHED, 0, 0, 0x1234, 0, 0);
        kevent64(kq, &k, 1, NULL, 0, 0, NULL);
        write(p[1], "x", 1);
        struct timespec two = {2, 0};
        out = (struct kevent64_s){0};
        r = kevent64(kq, NULL, 0, &out, 1, 0, &two);
        CHECK(r == 1 && out.ident == (uint64_t)p[0] && out.data == 1, "the next pipe on that number: %d ident %llu data %lld",
            r, out.ident, (long long)out.data);
        EV_SET64(&k, p[0], EVFILT_READ, EV_DELETE | EV_ENABLE | EV_UDATA_SPECIFIC, 0, 0, 0x1234, 0, 0);
        kevent64(kq, &k, 1, NULL, 0, 0, NULL);
    }
    close(p[0]);
    close(p[1]);
    close(kq);
    return bad;
}
