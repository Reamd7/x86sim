// tests/arm64/usr1dfl.c (GitHub issue #672): SIGUSR1 to a guest process, as on Darwin:
//   left at SIG_DFL: the process ends by it, sent by another process or raised by itself (the translator's memlog
//   handler took every such SIGUSR1 and the process ran on)
//   a handler of the process's own: runs (here: exit(7))
//   SIG_IGN: ignored (a later SIGTERM ends the process)
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: tests/arm64/run.sh usr1dfl.sim
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>

static int bad;
#define CHECK(ok, ...) do { printf("%s ", (ok) ? "ok " : "BAD"); printf(__VA_ARGS__); printf("\n"); if (!(ok)) bad++; } while (0)

static void on_usr1(int sig) { (void)sig; _exit(7); }

enum mode { DEFAULT_SENT, DEFAULT_RAISED, HANDLED, IGNORED };

// the child's wait status, or -1 if it was still running after 10 s (then killed)
static int run(enum mode m) {
    int go[2];
    pipe(go);
    pid_t pid = fork();
    if (pid == 0) {
        if (m == HANDLED)
            signal(SIGUSR1, on_usr1);
        if (m == IGNORED)
            signal(SIGUSR1, SIG_IGN);
        write(go[1], "x", 1);
        if (m == DEFAULT_RAISED)
            raise(SIGUSR1);
        for (;;)
            pause();
    }
    char c;
    read(go[0], &c, 1);
    if (m != DEFAULT_RAISED)
        kill(pid, SIGUSR1);
    if (m == IGNORED) {
        sleep(1);
        kill(pid, SIGTERM);
    }
    int status = 0;
    for (int i = 0; i < 100; i++) {
        if (waitpid(pid, &status, WNOHANG) == pid)
            return status;
        usleep(100000);
    }
    kill(pid, SIGKILL);
    waitpid(pid, &status, 0);
    return -1;
}

int main(void) {
    int s = run(DEFAULT_SENT);
    CHECK(s != -1 && WIFSIGNALED(s) && WTERMSIG(s) == SIGUSR1, "SIG_DFL, sent by the parent: status 0x%x (want killed by %d)", s, SIGUSR1);
    s = run(DEFAULT_RAISED);
    CHECK(s != -1 && WIFSIGNALED(s) && WTERMSIG(s) == SIGUSR1, "SIG_DFL, raised by itself: status 0x%x (want killed by %d)", s, SIGUSR1);
    s = run(HANDLED);
    CHECK(s != -1 && WIFEXITED(s) && WEXITSTATUS(s) == 7, "its own handler: status 0x%x (want exit 7)", s);
    s = run(IGNORED);
    CHECK(s != -1 && WIFSIGNALED(s) && WTERMSIG(s) == SIGTERM, "SIG_IGN, then SIGTERM: status 0x%x (want killed by %d)", s, SIGTERM);
    return bad;
}
