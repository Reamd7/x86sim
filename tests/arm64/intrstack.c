// x86Sim (darlingserver): thread_suspend / thread_resume of threads that wait in mach_msg, as JavaScriptCore's
// collector suspends its mutators. Darling delivers a suspension as a signal; the server handles the thread's
// interrupt_enter on a stack of its own and from there lets the interrupted call go on. When that call waits again
// with a continuation (a woken send that now waits for its reply; a receive whose message isn't there yet), the
// handler's stack must stay the handler's: before the fix it went back to the server's stack pool while the handler's
// frame was still on it, another thread took it, and the call's return then ran on that thread's frames (the server
// died of SIGSEGV here and there, and every process of the phone aborted).
// Each pair has a server thread (a port with a queue limit of 1, replies late), RPC clients (mach_msg send + receive:
// the send waits while the queue is full, then the receive waits for the late reply), a receiver (mach_msg receive
// only, its messages come late) and a suspender that suspends and resumes the clients and the receiver in a tight
// loop. Every reply and message is checked (exit 1); a thread that stops making progress is a failure (exit 4); a
// server that died shows as an abort or as the time limit of tests/arm64/run.sh.
// With "world" as 4th argument, a stopper per pair also stops the whole pair now and then, as a stop-the-world
// collector does: the server thread first, then the clients and the receiver (their states read), then resumes them
// all. A client whose send had just been woken by the server's receive when a suspension came goes on to wait for the
// reply; neither suspension may wait for that reply (the server that sends it may be suspended already), as XNU's
// thread_suspend doesn't wait for a thread blocked in the kernel. Before darlingserver matched that, the stopper
// waited in thread_suspend for ever and the pair stood still (exit 4).
// With "signals" in the 4th argument, a signaller per pair sends SIGUSR1 to the clients and the receiver; its handler
// waits 1 ms in a receive of its own, so that a suspension often interrupts a call made inside a signal handler (an
// interrupt nested in another). Every call's result is checked as before. ("world,signals" works, but slowly.)
// Usage: intrstack.sim [seconds=15] [pairs=6] [clients=2] [world|signals|world,signals]. Prints "intrstack: N calls, M messages, K suspensions"
// and exits 0 when nothing went wrong. Built on Linux (build/mac-build-arm64-tests.sh); run: tests/arm64/run.sh
#include <mach/mach.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define MAXP 32
#define MAXC 4

typedef struct {
	mach_msg_header_t h;
	uint32_t who, seq;
	mach_msg_trailer_t trailer;
} msg_t;

typedef struct {
	int index, clients;
	mach_port_t service;            // the server's port: queue limit 1
	mach_port_t inbox;              // the receiver's port
	mach_port_t threads[MAXC + 1];  // the clients' and the receiver's
	mach_port_t server_thread;
	pthread_t pthreads[MAXC + 1];   // the same threads, for pthread_kill
	_Atomic int ready;
	_Atomic unsigned long progress[MAXC + 1];
} pair_t;

static pair_t pairs[MAXP];
static _Atomic int stop, failed;
static int world, signals;
static _Atomic unsigned long usr1;
static _Atomic unsigned long calls, messages, suspensions, stops;

static double now(void) {
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return ts.tv_sec + ts.tv_nsec / 1e9;
}

static unsigned rnd(unsigned* s) {
	*s = *s * 1103515245 + 12345;
	return *s >> 8;
}

static void fail(const char* what, int pair, int who, kern_return_t kr) {
	// once the test is over, threads end (and a suspension of one finds it gone)
	if (atomic_load(&stop)) {
		return;
	}
	if (!atomic_exchange(&failed, 1)) {
		fprintf(stderr, "intrstack: pair %d thread %d: %s: 0x%x (%s)\n", pair, who, what, kr, mach_error_string(kr));
	}
	atomic_store(&stop, 1);
}

static mach_port_t new_port(int qlimit) {
	mach_port_t p;
	if (mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &p) != KERN_SUCCESS ||
	    mach_port_insert_right(mach_task_self(), p, p, MACH_MSG_TYPE_MAKE_SEND) != KERN_SUCCESS) {
		fprintf(stderr, "intrstack: port\n");
		exit(2);
	}
	if (qlimit) {
		mach_port_limits_t limits = { .mpl_qlimit = qlimit };
		mach_port_set_attributes(mach_task_self(), p, MACH_PORT_LIMITS_INFO, (mach_port_info_t) &limits,
			MACH_PORT_LIMITS_INFO_COUNT);
	}
	return p;
}

// answers each request late, so a client's receive waits again after its send went through
static void* server(void* arg) {
	pair_t* p = arg;
	unsigned seed = 7 + p->index;
	p->server_thread = mach_thread_self();
	atomic_fetch_add(&p->ready, 1);
	while (!atomic_load(&stop)) {
		usleep(rnd(&seed) % 300);  // the queue stays full a while: the second client waits in its send
		msg_t m = { 0 };
		kern_return_t kr = mach_msg(&m.h, MACH_RCV_MSG | MACH_RCV_TIMEOUT, 0, sizeof(m), p->service, 100,
			MACH_PORT_NULL);
		if (kr == MACH_RCV_TIMED_OUT) {
			continue;
		}
		if (kr != KERN_SUCCESS) {
			fail("server receive", p->index, -1, kr);
			break;
		}
		usleep(rnd(&seed) % 400);  // the reply comes late: the client's receive blocks
		msg_t r = { 0 };
		r.h.msgh_bits = MACH_MSGH_BITS(MACH_MSGH_BITS_REMOTE(m.h.msgh_bits), 0);
		r.h.msgh_remote_port = m.h.msgh_remote_port;
		r.h.msgh_size = sizeof(r) - sizeof(r.trailer);
		r.h.msgh_id = 2;
		r.who = m.who;
		r.seq = m.seq + 1;
		kr = mach_msg(&r.h, MACH_SEND_MSG, r.h.msgh_size, 0, MACH_PORT_NULL, 0, MACH_PORT_NULL);
		if (kr != KERN_SUCCESS) {
			fail("server reply", p->index, -1, kr);
			break;
		}
		// the receiver's message, also late
		msg_t n = { 0 };
		n.h.msgh_bits = MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, 0);
		n.h.msgh_remote_port = p->inbox;
		n.h.msgh_size = sizeof(n) - sizeof(n.trailer);
		n.h.msgh_id = 3;
		n.seq = m.seq;
		mach_msg(&n.h, MACH_SEND_MSG | MACH_SEND_TIMEOUT, n.h.msgh_size, 0, MACH_PORT_NULL, 0, MACH_PORT_NULL);
	}
	return NULL;
}

typedef struct {
	pair_t* p;
	int who;
} role_t;

// mach_msg send + receive: an RPC, as most of a phone's mach calls
static void* client(void* arg) {
	role_t* r = arg;
	pair_t* p = r->p;
	p->threads[r->who] = mach_thread_self();
	p->pthreads[r->who] = pthread_self();
	mach_port_t reply = new_port(0);
	atomic_fetch_add(&p->ready, 1);
	for (uint32_t seq = 1; !atomic_load(&stop); seq += 2) {
		msg_t m = { 0 };
		m.h.msgh_bits = MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MAKE_SEND_ONCE);
		m.h.msgh_remote_port = p->service;
		m.h.msgh_local_port = reply;
		m.h.msgh_size = sizeof(m) - sizeof(m.trailer);
		m.h.msgh_id = 1;
		m.who = r->who;
		m.seq = seq;
		kern_return_t kr = mach_msg(&m.h, MACH_SEND_MSG | MACH_RCV_MSG, m.h.msgh_size, sizeof(m), reply, 0,
			MACH_PORT_NULL);
		if (kr != KERN_SUCCESS) {
			fail("client rpc", p->index, r->who, kr);
			break;
		}
		if (m.h.msgh_id != 2 || m.who != (uint32_t) r->who || m.seq != seq + 1) {
			fprintf(stderr, "intrstack: pair %d client %d: reply id %d who %u seq %u, expected seq %u\n", p->index,
				r->who, m.h.msgh_id, m.who, m.seq, seq + 1);
			fail("client reply", p->index, r->who, 0);
			break;
		}
		atomic_fetch_add(&p->progress[r->who], 1);
		atomic_fetch_add(&calls, 1);
	}
	return NULL;
}

// mach_msg receive only; its messages come late
static void* receiver(void* arg) {
	role_t* r = arg;
	pair_t* p = r->p;
	p->threads[r->who] = mach_thread_self();
	p->pthreads[r->who] = pthread_self();
	atomic_fetch_add(&p->ready, 1);
	while (!atomic_load(&stop)) {
		msg_t m = { 0 };
		kern_return_t kr = mach_msg(&m.h, MACH_RCV_MSG | MACH_RCV_TIMEOUT, 0, sizeof(m), p->inbox, 200,
			MACH_PORT_NULL);
		if (kr == MACH_RCV_TIMED_OUT) {
			continue;
		}
		if (kr != KERN_SUCCESS || m.h.msgh_id != 3) {
			fail("receiver", p->index, r->who, kr);
			break;
		}
		atomic_fetch_add(&p->progress[r->who], 1);
		atomic_fetch_add(&messages, 1);
	}
	return NULL;
}

static void* suspender(void* arg) {
	pair_t* p = arg;
	unsigned seed = 99 + p->index;
	int n = p->clients + 1;
	while (atomic_load(&p->ready) < n + 1) {
		usleep(1000);
	}
	while (!atomic_load(&stop)) {
		mach_port_t t = p->threads[rnd(&seed) % n];
		kern_return_t kr = thread_suspend(t);
		if (kr != KERN_SUCCESS) {
			fail("thread_suspend", p->index, -2, kr);
			break;
		}
		if (rnd(&seed) & 1) {
			arm_thread_state64_t st;
			mach_msg_type_number_t cnt = ARM_THREAD_STATE64_COUNT;
			thread_get_state(t, ARM_THREAD_STATE64, (thread_state_t) &st, &cnt);
		}
		kr = thread_resume(t);
		if (kr != KERN_SUCCESS) {
			fail("thread_resume", p->index, -2, kr);
			break;
		}
		atomic_fetch_add(&suspensions, 1);
		if (rnd(&seed) % 4 == 0) {
			usleep(rnd(&seed) % 100);
		}
	}
	return NULL;
}

// "world": stops the whole pair now and then, the server thread first, as a stop-the-world collector does, while the
// suspender goes on with its own suspensions
static void* stopper(void* arg) {
	pair_t* p = arg;
	unsigned seed = 31 + p->index;
	int n = p->clients + 1;
	while (atomic_load(&p->ready) < n + 1) {
		usleep(1000);
	}
	while (!atomic_load(&stop)) {
		// the server first: from here on a client's reply can't come
		kern_return_t kr = thread_suspend(p->server_thread);
		int i = 0;
		for (; i < n && kr == KERN_SUCCESS; i++) {
			kr = thread_suspend(p->threads[i]);
			arm_thread_state64_t st;
			mach_msg_type_number_t cnt = ARM_THREAD_STATE64_COUNT;
			if (kr == KERN_SUCCESS) {
				kr = thread_get_state(p->threads[i], ARM_THREAD_STATE64, (thread_state_t) &st, &cnt);
			}
		}
		if (kr != KERN_SUCCESS) {
			fail("stopper: thread_suspend / thread_get_state", p->index, i - 1, kr);
			break;
		}
		while (--i >= 0 && kr == KERN_SUCCESS) {
			kr = thread_resume(p->threads[i]);
		}
		if (kr == KERN_SUCCESS) {
			kr = thread_resume(p->server_thread);
		}
		if (kr != KERN_SUCCESS) {
			fail("stopper: thread_resume", p->index, -3, kr);
			break;
		}
		atomic_fetch_add(&suspensions, n + 1);
		atomic_fetch_add(&stops, 1);
		usleep(rnd(&seed) % 2000);
	}
	return NULL;
}

static mach_port_t empty_port;

// waits in the server too (a receive on a port nobody sends to, 1 ms): a suspension that comes now interrupts this
// call inside the handler of the signal (an interrupt nested in another); only its own time-out may end it
static void on_usr1(int sig) {
	(void) sig;
	msg_t m;
	kern_return_t kr = mach_msg(&m.h, MACH_RCV_MSG | MACH_RCV_TIMEOUT, 0, sizeof(m), empty_port, 1, MACH_PORT_NULL);
	if (kr != MACH_RCV_TIMED_OUT) {
		fail("receive in a signal handler", -1, -1, kr);
	}
	atomic_fetch_add(&usr1, 1);
}

// "signals": an application's signals for the clients and the receiver too, so that one can come while the thread
// handles its suspension (a nested interrupt)
static void* signaller(void* arg) {
	pair_t* p = arg;
	unsigned seed = 57 + p->index;
	int n = p->clients + 1;
	while (atomic_load(&p->ready) < n + 1) {
		usleep(1000);
	}
	while (!atomic_load(&stop)) {
		pthread_kill(p->pthreads[rnd(&seed) % n], SIGUSR1);
		usleep(rnd(&seed) % 500);
	}
	return NULL;
}

int main(int argc, char** argv) {
	int seconds = argc > 1 ? atoi(argv[1]) : 15;
	int npairs = argc > 2 ? atoi(argv[2]) : 6;
	int nclients = argc > 3 ? atoi(argv[3]) : 2;
	world = argc > 4 && strstr(argv[4], "world");
	signals = argc > 4 && strstr(argv[4], "signals");
	if (signals) {
		empty_port = new_port(0);
		struct sigaction sa = { 0 };
		sa.sa_handler = on_usr1;
		sa.sa_flags = SA_RESTART;
		sigaction(SIGUSR1, &sa, NULL);
	}
	if (npairs < 1 || npairs > MAXP || nclients < 1 || nclients > MAXC) {
		fprintf(stderr, "usage: intrstack.sim [seconds] [pairs<=%d] [clients<=%d] [world|signals|world,signals]\n", MAXP, MAXC);
		return 2;
	}
	static role_t roles[MAXP][MAXC + 1];
	pthread_t th;
	for (int i = 0; i < npairs; i++) {
		pair_t* p = &pairs[i];
		p->index = i;
		p->clients = nclients;
		p->service = new_port(1);
		p->inbox = new_port(0);
		pthread_create(&th, NULL, server, p);
		for (int c = 0; c <= nclients; c++) {
			roles[i][c] = (role_t) { p, c };
			pthread_create(&th, NULL, c < nclients ? client : receiver, &roles[i][c]);
		}
		pthread_create(&th, NULL, suspender, p);
		if (world) {
			pthread_create(&th, NULL, stopper, p);
		}
		if (signals) {
			pthread_create(&th, NULL, signaller, p);
		}
	}
	// every thread has to move on: a call whose return was lost (or a resume) leaves its thread waiting forever
	unsigned long last[MAXP][MAXC + 1] = { 0 };
	double seen[MAXP][MAXC + 1];
	double start = now(), end = start + seconds;
	for (int i = 0; i < npairs; i++) {
		for (int c = 0; c <= nclients; c++) {
			seen[i][c] = start;
		}
	}
	while (!atomic_load(&stop) && now() < end) {
		usleep(200000);
		double t = now();
		for (int i = 0; i < npairs && !atomic_load(&stop); i++) {
			for (int c = 0; c <= nclients; c++) {
				unsigned long v = atomic_load(&pairs[i].progress[c]);
				if (v != last[i][c]) {
					last[i][c] = v;
					seen[i][c] = t;
				} else if (t - seen[i][c] > 10) {
					fprintf(stderr, "intrstack: pair %d thread %d made no progress for 10 s (%lu done)\n", i, c, v);
					atomic_store(&failed, 4);
					atomic_store(&stop, 1);
				}
			}
		}
	}
	atomic_store(&stop, 1);
	// the threads aren't joined: a client can be waiting for a reply that its stopped server never sends
	printf("intrstack: %lu calls, %lu messages, %lu suspensions, %lu stops, %lu signals in %.1f s\n",
		atomic_load(&calls), atomic_load(&messages), atomic_load(&suspensions), atomic_load(&stops), atomic_load(&usr1),
		now() - start);
	fflush(stdout);
	_exit(atomic_load(&failed));
}
