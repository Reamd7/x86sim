// x86Sim (GitHub issue #375, chronod with the widgets feature): the last event of a deleted EVFILT_MACHPORT knote must
// carry a message the receiver can still read. Darling receives a knote's message into a buffer of the knote's (XNU:
// into the receiving thread's data area) while a thread waits; deleting the knote before that event was copied out
// gives EINPROGRESS, and the event comes later, flagged EV_DELETE. The buffer was freed with the knote at the end of
// the kevent call that copied that event out, so its receiver read freed memory: chronod's workloop thread faulted in
// _dispatch_kevent_mach_msg_recv once libmalloc had unmapped it.
// Two ports get a message each from another thread while the main thread waits in a kevent64 call with room for one
// event: both messages are taken off the ports, the second stays queued in the kqueue. That second knote is deleted and
// its last event read; its message must still be the one that was sent. The program runs itself again with
// MallocScribble=1, so freed memory that is still mapped reads 0x55. (Before the fix: a SIGSEGV in intact(), the
// buffer already unmapped, or BAD.) On a Mac the second message stays on its port, the delete succeeds and no event
// follows: also a pass ("0 late events checked").
// Prints "machlate: ok (N late events checked)" and exits 0; a damaged message prints "BAD" and exits 1.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: tests/arm64/run.sh machlate.sim
#include <errno.h>
#include <mach/mach.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/event.h>
#include <unistd.h>

struct msg { mach_msg_header_t h; char text[32]; };

static void send_message(mach_port_t p, int id) {
    struct msg m = {0};
    m.h.msgh_bits = MACH_MSGH_BITS(MACH_MSG_TYPE_MAKE_SEND, 0);
    m.h.msgh_size = sizeof m;
    m.h.msgh_remote_port = p;
    m.h.msgh_id = id;
    snprintf(m.text, sizeof m.text, "machlate message %d", id);
    mach_msg(&m.h, MACH_SEND_MSG, sizeof m, 0, MACH_PORT_NULL, 0, MACH_PORT_NULL);
}

// sent while the main thread waits in kevent64: the kernel (here darlingserver) takes them for its knotes
static mach_port_t g_ports[2];
static int g_ids[2];
static void *sender(void *arg) {
    (void)arg;
    usleep(20000);
    for (int k = 0; k < 2; k++) send_message(g_ports[k], g_ids[k]);
    return NULL;
}

static int intact(const struct kevent64_s *e) {
    const struct msg *m = (const struct msg *)e->ext[0];
    char want[32];
    snprintf(want, sizeof want, "machlate message %d", (int)e->udata);
    return m && m->h.msgh_id == (int)e->udata && !strcmp(m->text, want);
}

int main(int argc, char **argv) {
    if (!getenv("MallocScribble")) {
        setenv("MallocScribble", "1", 1);
        execv(argv[0], argv);
        perror("execv");
    }
    int late = 0, bad = 0;
    for (int round = 0; round < 50; round++) {
        int kq = kqueue();
        mach_port_t *p = g_ports;
        struct kevent64_s ch[2], ev, rc[2];
        for (int k = 0; k < 2; k++) {  // as libdispatch registers a mach channel: the kernel receives the message
            mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &p[k]);
            g_ids[k] = 2 * round + 1 + k;
            EV_SET64(&ch[k], p[k], EVFILT_MACHPORT, EV_ADD | EV_ENABLE | EV_DISPATCH | EV_UDATA_SPECIFIC,
                     MACH_RCV_MSG, 0, g_ids[k], 0, 0);
        }
        kevent64(kq, ch, 2, NULL, 0, 0, NULL);
        pthread_t t;
        pthread_create(&t, NULL, sender, NULL);
        struct timespec ts = {2, 0};
        const int n1 = kevent64(kq, NULL, 0, &ev, 1, 0, &ts);
        pthread_join(t, NULL);
        if (n1 != 1) { printf("BAD round %d: no first event\n", round); bad++; break; }
        const int other = ev.ident == p[0];
        EV_SET64(&ch[0], p[other], EVFILT_MACHPORT, EV_DELETE | EV_DISPATCH | EV_UDATA_SPECIFIC | EV_RECEIPT, 0, 0,
                 2 * round + 1 + other, 0, 0);
        kevent64(kq, ch, 1, rc, 1, 0, NULL);
        if (rc[0].data == EINPROGRESS) {  // the message was taken: its event, flagged EV_DELETE, ends the knote
            struct timespec t2 = {2, 0};
            int n = kevent64(kq, NULL, 0, &ev, 1, 0, &t2);
            if (n == 1 && (ev.flags & EV_DELETE) && ev.ext[0]) {
                late++;
                if (!intact(&ev)) {
                    const unsigned char *b = (const unsigned char *)ev.ext[0];
                    printf("BAD round %d: the late event's message at %#llx reads %02x %02x %02x %02x (id %d)\n", round,
                           (unsigned long long)ev.ext[0], b[0], b[1], b[2], b[3], (int)ev.udata);
                    bad++;
                }
            } else {
                printf("BAD round %d: delete said EINPROGRESS, then %d events (flags %#x)\n", round, n, n == 1 ? ev.flags : 0);
                bad++;
            }
        }
        close(kq);
        for (int k = 0; k < 2; k++) mach_port_mod_refs(mach_task_self(), p[k], MACH_PORT_RIGHT_RECEIVE, -1);
    }
    printf("machlate: %s (%d late events checked)\n", bad ? "BAD" : "ok", late);
    return bad != 0;
}
