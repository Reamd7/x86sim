// x86Sim (GitHub issue #765): an EVFILT_MACHPORT knote that receives its messages (MACH_RCV_MSG) but has no buffer
// of its own (ext[1] == 0: x86Sim's workqueue and workloops) gets them in Darling in one buffer of the knote's. With
// two threads waiting on the kqueue, the knote was armed again for the second while the first had not yet copied its
// event out, and the second message replaced the first in that buffer: the first thread's event then described the
// second message. That message was handled twice and the first one never (its rights lost, the second message's
// rights taken twice). metalhostd's libdispatch dropped a voucher reference that way and later trapped in
// _dispatch_mach_msg_send ("Voucher port corruption").
// Here threads wait on one kqueue for one EV_DISPATCH knote, as libdispatch's mach channels do, read each message
// after a pause (as a workqueue thread reads it after the manager handed the event over) and enable the knote again;
// another thread sends numbered messages, in pairs: the second arrives a random moment after the first, while the
// thread that got the first returns it (with messages already queued, Darling's server leaves the next one for the
// thread to ask for, and nothing went wrong). 256 idle knotes on the same kqueue, as a process with many mach channels
// has, make that moment longer: Darling walks them all as a thread stops waiting. Each message must be seen exactly
// once. Each also carries one of a few vouchers (COPY_SEND), received with MACH_RCV_VOUCHER and deallocated once per
// message handled, as libdispatch does: a message handled twice takes a reference the test still holds, and its next
// send with that voucher fails with MACH_SEND_INVALID_VOUCHER (libdispatch's "Voucher port corruption").
// Mode "own": the knote has a receive buffer of its own (ext[0], ext[1]), which held one message the same way.
// Before the fix this failed within the first few dozen messages, on an idle host too; after, 0 of tens of thousands.
// On a Mac (no buffer: the message stays queued, MACH_RCV_TOO_LARGE; own buffer: received there at delivery) the
// receiver gets each message once; also a pass.
// Prints "machdup: ok (...)" and exits 0; a message seen twice or lost, or a lost voucher reference, prints "BAD" and
// exits 1.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run by hand (CI runs no guest Darling tests):
// tests/arm64/run.sh machdup.sim [secs [readers [knote|own [idle knotes]]]]
#include <errno.h>
#include <mach/mach.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/event.h>
#include <time.h>
#include <unistd.h>

#define NMSG (1 << 20)
struct msg { mach_msg_header_t h; uint32_t seq; char pad[64]; };
struct rmsg { struct msg m; mach_msg_max_trailer_t t; };

static mach_port_t port;
static int kq;
static atomic_int stop, bad;
static atomic_long too_large, duplicates, invalid_vouchers;
static _Atomic unsigned char seen[NMSG];

#define BAD(...) do { if (atomic_fetch_add(&bad, 1) < 10) { printf("BAD: " __VA_ARGS__); printf("\n"); fflush(stdout); } } while (0)

// a few vouchers (USER_DATA), one reference each held by the test the whole time
#define NVOUCHERS 8
static mach_voucher_t vouchers[NVOUCHERS];

static mach_voucher_t make_voucher(uint64_t tag)
{
	uint8_t recipe[sizeof(mach_voucher_attr_recipe_data_t) + sizeof tag];
	mach_voucher_attr_recipe_data_t r = {
		.key = MACH_VOUCHER_ATTR_KEY_USER_DATA,
		.command = MACH_VOUCHER_ATTR_USER_DATA_STORE,
		.content_size = sizeof tag,
	};
	memcpy(recipe, &r, sizeof r);
	memcpy(recipe + sizeof r, &tag, sizeof tag);
	mach_voucher_t kv = MACH_PORT_NULL;
	kern_return_t kr = host_create_mach_voucher(mach_host_self(), (mach_voucher_attr_raw_recipe_array_t)recipe,
		sizeof recipe, &kv);
	if (kr != KERN_SUCCESS || kv == MACH_PORT_NULL) {
		printf("machdup: host_create_mach_voucher: %s (0x%x)\n", mach_error_string(kr), kr);
		exit(1);
	}
	return kv;
}

// what libdispatch does with the voucher of a message it handled: the reference that came with it goes
static void drop_voucher(const mach_msg_header_t *h, const char *how)
{
	if (h->msgh_voucher_port == MACH_PORT_NULL) {
		BAD("%s: message %u came without its voucher", how, ((const struct msg *)h)->seq);
		return;
	}
	kern_return_t kr = mach_port_deallocate(mach_task_self(), h->msgh_voucher_port);
	if (kr != KERN_SUCCESS)
		BAD("%s: mach_port_deallocate(voucher 0x%x): %s (0x%x)", how, h->msgh_voucher_port, mach_error_string(kr), kr);
}

// each round sends this many messages to a new port, while its readers start waiting
#define ROUND_MSGS 200
static uint32_t round_base;

static atomic_long sent, received;

// Messages come in pairs, each pair when the port is empty and the readers wait: the first is received for a waiting
// thread, the second arrives a moment later (a random spin), while that thread stops waiting and returns the first.
// Darling went wrong only then: with messages queued the server leaves the next one for the thread to ask for.
static void *sender(void *arg)
{
	unsigned seed = (unsigned)(uintptr_t)arg;
	uint32_t seq = round_base;
	while (!atomic_load(&stop) && seq < round_base + ROUND_MSGS && seq < NMSG) {
		if ((seq & 1) == 0) {
			// the previous pair handled (or 100 ms)
			for (int w = 0; w < 100000 && atomic_load(&received) < atomic_load(&sent) && !atomic_load(&stop); w++)
				usleep(1);
		} else {
			for (volatile unsigned k = rand_r(&seed) % 20000; k > 0; k--)
				;
		}
		struct msg m;
		memset(&m, 0, sizeof m);
		mach_voucher_t kv = vouchers[seq % NVOUCHERS];
		m.h.msgh_bits = MACH_MSGH_BITS_SET(MACH_MSG_TYPE_MAKE_SEND, 0, MACH_MSG_TYPE_COPY_SEND, 0);
		m.h.msgh_size = sizeof m;
		m.h.msgh_remote_port = port;
		m.h.msgh_voucher_port = kv;
		m.h.msgh_id = 765;
		m.seq = seq;
		mach_msg_return_t mr = mach_msg(&m.h, MACH_SEND_MSG | MACH_SEND_TIMEOUT, sizeof m, 0, MACH_PORT_NULL, 100,
			MACH_PORT_NULL);
		// a failed send may hand the voucher back pseudo-received (MOVE_SEND, one more reference): drop that one
		if (mr != MACH_MSG_SUCCESS && MACH_MSGH_BITS_VOUCHER(m.h.msgh_bits) == MACH_MSG_TYPE_MOVE_SEND &&
				m.h.msgh_voucher_port != MACH_PORT_NULL)
			mach_port_deallocate(mach_task_self(), m.h.msgh_voucher_port);
		if (mr == MACH_MSG_SUCCESS) {
			seq++;
			atomic_fetch_add(&sent, 1);
		} else if (mr == MACH_SEND_INVALID_VOUCHER) {
			atomic_fetch_add(&invalid_vouchers, 1);
			BAD("send: MACH_SEND_INVALID_VOUCHER for voucher 0x%x, which this task holds a reference on "
				"(libdispatch: \"Voucher port corruption\")", kv);
			break;
		} else if (mr != MACH_SEND_TIMED_OUT) {
			BAD("send: %s (0x%x)", mach_error_string(mr), mr);
			break;
		}
	}
	return NULL;
}

static void take(const mach_msg_header_t *h, const char *how)
{
	uint32_t seq = ((const struct msg *)h)->seq;
	drop_voucher(h, how);
	if (seq >= NMSG) {
		BAD("%s: message with sequence %u", how, seq);
		return;
	}
	if (atomic_fetch_add(&seen[seq], 1) != 0) {
		uint64_t tid = 0;
		pthread_threadid_np(NULL, &tid);
		atomic_fetch_add(&duplicates, 1);
		BAD("%s: message %u handled twice (thread %llu)", how, seq, (unsigned long long)tid);
	}
	atomic_fetch_add(&received, 1);
}

// "own" mode: the knote has a receive buffer of its own (ext[0], ext[1]), as a caller may register; the server
// receives into it, and it holds one message just as the knote's buffer does
static struct rmsg own_buffer;
static int own_mode;
static uint64_t hot_ext0, hot_ext1;

static void enable(void)
{
	struct kevent64_s ev;
	EV_SET64(&ev, port, EVFILT_MACHPORT, EV_ENABLE | EV_DISPATCH, MACH_RCV_MSG | MACH_RCV_VOUCHER, 0, 1, hot_ext0,
		hot_ext1);
	if (kevent64(kq, &ev, 1, NULL, 0, 0, NULL) != 0)
		BAD("kevent64 EV_ENABLE: %s", strerror(errno));
}

static void *reader(void *arg)
{
	unsigned seed = (unsigned)(uintptr_t)arg;
	while (!atomic_load(&stop)) {
		struct kevent64_s out;
		struct timespec ts = { 0, 50 * 1000 * 1000 };
		int n = kevent64(kq, NULL, 0, &out, 1, 0, &ts);
		if (n < 0 && errno != EINTR)
			BAD("kevent64: %s", strerror(errno));
		if (n <= 0)
			continue;
		if (out.fflags == MACH_MSG_SUCCESS && out.ext[0] != 0) {
			// read it a little later, as a workqueue thread does after the manager handed the event over
			if (rand_r(&seed) & 1)
				usleep(rand_r(&seed) % 300);
			const struct msg *m = (const struct msg *)(uintptr_t)out.ext[0];
			if (m->h.msgh_id != 765 || out.ext[1] < sizeof *m)
				BAD("event message: id %d, size %llu", m->h.msgh_id, (unsigned long long)out.ext[1]);
			else
				take(&m->h, "kevent64 event");
		} else if (out.fflags == MACH_RCV_TOO_LARGE) {
			// no buffer: the message is still queued (XNU); take it
			struct rmsg r;
			mach_msg_return_t mr = mach_msg(&r.m.h, MACH_RCV_MSG | MACH_RCV_VOUCHER | MACH_RCV_TIMEOUT, 0, sizeof r, port, 0,
				MACH_PORT_NULL);
			if (mr == MACH_MSG_SUCCESS) {
				atomic_fetch_add(&too_large, 1);
				take(&r.m.h, "mach_msg after MACH_RCV_TOO_LARGE");
			} else if (mr != MACH_RCV_TIMED_OUT) {
				BAD("mach_msg: %s (0x%x)", mach_error_string(mr), mr);
			}
		} else {
			BAD("event: fflags 0x%x ext0 0x%llx", out.fflags, (unsigned long long)out.ext[0]);
		}
		enable();
	}
	return NULL;
}

int main(int argc, char **argv)
{
	int secs = argc > 1 ? atoi(argv[1]) : 10;
	int nreaders = argc > 2 ? atoi(argv[2]) : 8;
	own_mode = argc > 3 && !strcmp(argv[3], "own");
	int nidle = argc > 4 ? atoi(argv[4]) : 256;
	setvbuf(stdout, NULL, _IOLBF, 0);
	for (int i = 0; i < NVOUCHERS; i++)
		vouchers[i] = make_voucher(0x765000 + i);
	pthread_t r[16], s;
	if (nreaders > 16)
		nreaders = 16;
	if (own_mode) {
		hot_ext0 = (uint64_t)(uintptr_t)&own_buffer;
		hot_ext1 = sizeof own_buffer;
	}

	// idle knotes on the same kqueue, as a process with many mach channels has: Darling walks them all when a thread
	// stops waiting, between giving the busy knote to another waiter and copying its own event out (the window)
	kq = kqueue();
	for (int i = 0; i < nidle; i++) {
		mach_port_t idle = MACH_PORT_NULL;
		mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &idle);
		struct kevent64_s ev;
		EV_SET64(&ev, idle, EVFILT_MACHPORT, EV_ADD | EV_ENABLE | EV_DISPATCH, MACH_RCV_MSG | MACH_RCV_VOUCHER, 0, 2, 0, 0);
		if (kevent64(kq, &ev, 1, NULL, 0, 0, NULL) != 0) {
			printf("machdup: kevent64 EV_ADD (idle %d): %s\n", i, strerror(errno));
			return 1;
		}
	}

	struct timespec t0, t;
	clock_gettime(CLOCK_MONOTONIC, &t0);
	int rounds = 0;
	do {
		// a new port and knote (the newest, so Darling looks at it first); the readers start waiting as the messages
		// come
		mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &port);
		mach_port_limits_t l = { .mpl_qlimit = MACH_PORT_QLIMIT_LARGE };
		mach_port_set_attributes(mach_task_self(), port, MACH_PORT_LIMITS_INFO, (mach_port_info_t)&l,
			MACH_PORT_LIMITS_INFO_COUNT);
		struct kevent64_s ev;
		EV_SET64(&ev, port, EVFILT_MACHPORT, EV_ADD | EV_ENABLE | EV_DISPATCH, MACH_RCV_MSG | MACH_RCV_VOUCHER, 0, 1,
			hot_ext0, hot_ext1);
		if (kevent64(kq, &ev, 1, NULL, 0, 0, NULL) != 0) {
			printf("machdup: kevent64 EV_ADD: %s\n", strerror(errno));
			return 1;
		}
		atomic_store(&stop, 0);
		long before = atomic_load(&received);
		pthread_create(&s, NULL, sender, (void *)(uintptr_t)(rounds + 1));
		for (int i = 0; i < nreaders; i++)
			pthread_create(&r[i], NULL, reader, (void *)(uintptr_t)(rounds * 16 + i + 1));
		pthread_join(s, NULL);
		long round_sent = atomic_load(&sent) - round_base;
		// until the readers have them all (or 2 s)
		for (int w = 0; w < 200 && atomic_load(&received) - before < round_sent && atomic_load(&bad) < 10; w++)
			usleep(10 * 1000);
		atomic_store(&stop, 1);
		for (int i = 0; i < nreaders; i++)
			pthread_join(r[i], NULL);
		// what is left on the port
		struct rmsg rm;
		while (mach_msg(&rm.m.h, MACH_RCV_MSG | MACH_RCV_VOUCHER | MACH_RCV_TIMEOUT, 0, sizeof rm, port, 0,
				MACH_PORT_NULL) == MACH_MSG_SUCCESS)
			take(&rm.m.h, "drain");
		EV_SET64(&ev, port, EVFILT_MACHPORT, EV_DELETE, 0, 0, 1, 0, 0);
		kevent64(kq, &ev, 1, NULL, 0, 0, NULL);
		mach_port_mod_refs(mach_task_self(), port, MACH_PORT_RIGHT_RECEIVE, -1);
		round_base += (uint32_t)round_sent;
		rounds++;
		clock_gettime(CLOCK_MONOTONIC, &t);
	} while (t.tv_sec - t0.tv_sec < secs && atomic_load(&bad) < 10 && round_base + ROUND_MSGS <= NMSG);

	long lost = 0;
	for (long i = 0; i < atomic_load(&sent); i++)
		if (atomic_load(&seen[i]) == 0)
			lost++;
	if (lost)
		BAD("%ld of %ld messages never handled", lost, atomic_load(&sent));
	// every message's voucher reference went with it: the test's own one is left
	for (int i = 0; i < NVOUCHERS; i++) {
		mach_port_urefs_t refs = 0;
		kern_return_t kr = mach_port_get_refs(mach_task_self(), vouchers[i], MACH_PORT_RIGHT_SEND, &refs);
		if (kr != KERN_SUCCESS || refs != 1)
			BAD("voucher 0x%x: %u send references (%s), expected 1", vouchers[i], refs, mach_error_string(kr));
	}

	close(kq);
	printf("machdup: %s (%d secs, %s buffer, %d idle knotes, %d rounds, %d readers: %ld sent, %ld handled, %ld through MACH_RCV_TOO_LARGE, %ld twice, "
		"%ld lost, %ld sends refused with MACH_SEND_INVALID_VOUCHER)\n", atomic_load(&bad) ? "BAD" : "ok", secs,
		own_mode ? "own" : "no", nidle, rounds,
		nreaders,
		atomic_load(&sent), atomic_load(&received), atomic_load(&too_large), atomic_load(&duplicates), lost,
		atomic_load(&invalid_vouchers));
	return atomic_load(&bad) ? 1 : 0;
}
