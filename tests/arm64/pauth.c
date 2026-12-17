// x86Sim #676: pointer authentication in an arm64 (not arm64e) simulator process. Built with
// -mbranch-protection=standard (paciasp / retaa, as Flutter's prebuilt sqlite3.framework) plus the PAuth
// instructions written out. Prints what each one gives, so a run on Apple's simulator and one on x86Sim compare:
// "same" where the instruction left the pointer unchanged, otherwise the value. A wrong authentication runs in a
// child (it may fault).
// Build: build/mac-build-arm64-tests.sh (pauth.sim and pauth.mac), e.g. xcrun -sdk iphonesimulator clang -arch arm64 \
//   -mios-simulator-version-min=17.0 -Xclang -target-feature -Xclang +pauth -mbranch-protection=standard -O1 pauth.c
// pauth.mac: the same for macOS (xcrun -sdk macosx clang -arch arm64 ...): an arm64
// process on the same kernel as a simulator process, run on the Mac where simctl is not at hand
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>

typedef uint64_t u64;

__attribute__((noinline)) int leaf(int x) { return x * 3 + 1; }
// non-leaf: paciasp ... retaa with -mbranch-protection=standard on an armv8.3+ CPU
__attribute__((noinline)) int nonleaf(int x) {
    volatile int y = leaf(x);
    return leaf(y) + 1;
}

#define OP2(name, insn)                                                  \
    static u64 name(u64 p, u64 m) {                                      \
        __asm__ volatile(insn " %0, %1" : "+r"(p) : "r"(m));             \
        return p;                                                        \
    }
#define OP1(name, insn)                                                  \
    static u64 name(u64 p) {                                             \
        __asm__ volatile(insn " %0" : "+r"(p));                          \
        return p;                                                        \
    }
OP2(pacia, "pacia") OP2(autia, "autia") OP2(pacib, "pacib") OP2(autib, "autib")
OP2(pacda, "pacda") OP2(autda, "autda") OP2(pacdb, "pacdb") OP2(autdb, "autdb")
OP1(paciza, "paciza") OP1(autiza, "autiza") OP1(pacdza, "pacdza") OP1(autdza, "autdza") OP1(pacdzb, "pacdzb")
OP1(xpaci, "xpaci") OP1(xpacd, "xpacd")

static u64 pacga(u64 n, u64 m) {
    u64 d;
    __asm__ volatile("pacga %0, %1, %2" : "=r"(d) : "r"(n), "r"(m));
    return d;
}
static u64 xpaclri(u64 p) {
    __asm__ volatile("mov x30, %0\n xpaclri\n mov %0, x30" : "+r"(p) : : "x30");
    return p;
}
static u64 pacia1716(u64 p, u64 m) {  // hint-space form: x17 signed with x16
    __asm__ volatile("mov x17, %0\n mov x16, %1\n pacia1716\n mov %0, x17" : "+r"(p) : "r"(m) : "x16", "x17");
    return p;
}
static int blraa(u64 fn, u64 m, int arg) {
    register u64 x0 __asm__("x0") = (u64)arg;
    __asm__ volatile("blraa %1, %2" : "+r"(x0) : "r"(fn), "r"(m)
                     : "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10", "x11", "x12", "x13", "x14", "x15",
                       "x16", "x17", "x30", "memory", "cc");
    return (int)x0;
}
static u64 ldraa(u64 p) {
    u64 v;
    __asm__ volatile("ldraa %0, [%1]" : "=r"(v) : "r"(p) : "memory");
    return v;
}
static u64 ldrab_pre(u64* p) {  // writeback form: ldrab x, [p, #8]! (*p: the base after it)
    u64 v, b = *p;
    __asm__ volatile("ldrab %0, [%1, #8]!" : "=r"(v), "+r"(b) : : "memory");
    *p = b;
    return v;
}

static void show(const char* name, u64 in, u64 out) {
    if (in == out) printf("%-28s same\n", name);
    else printf("%-28s 0x%016llx (in 0x%016llx)\n", name, (unsigned long long)out, (unsigned long long)in);
}

int main(void) {
    const u64 fn = xpaci((u64)(uintptr_t)&leaf), m = 0x1234;
    static u64 data[2] = {0x1111111111111111ull, 0x2222222222222222ull};
    const u64 dp = (u64)(uintptr_t)data;

    printf("nonleaf(5) = %d (want 50)\n", nonleaf(5));

    const u64 sia = pacia(fn, m), sib = pacib(fn, m), sda = pacda(dp, m), sdb = pacdb(dp, m);
    show("pacia", fn, sia);
    show("pacib", fn, sib);
    show("pacda", dp, sda);
    show("pacdb", dp, sdb);
    show("paciza", fn, paciza(fn));
    show("pacdza", dp, pacdza(dp));
    show("pacia1716", fn, pacia1716(fn, m));
    printf("autia(pacia) round trip      %s\n", autia(sia, m) == fn ? "ok" : "BAD");
    printf("autib(pacib) round trip      %s\n", autib(sib, m) == fn ? "ok" : "BAD");
    printf("autda(pacda) round trip      %s\n", autda(sda, m) == dp ? "ok" : "BAD");
    printf("autdb(pacdb) round trip      %s\n", autdb(sdb, m) == dp ? "ok" : "BAD");
    printf("autiza(paciza) round trip    %s\n", autiza(paciza(fn)) == fn ? "ok" : "BAD");
    printf("autdza(pacdza) round trip    %s\n", autdza(pacdza(dp)) == dp ? "ok" : "BAD");
    printf("xpaci(pacia) strips          %s\n", xpaci(sia) == fn ? "ok" : "BAD");
    printf("xpacd(pacda) strips          %s\n", xpacd(sda) == dp ? "ok" : "BAD");
    printf("xpaclri(pacia) strips        %s\n", xpaclri(sia) == fn ? "ok" : "BAD");
    // bits a pointer can carry above the address: a top-byte tag, bits 47-55 (x86Sim: 47-bit user addresses)
    const u64 tagged = 0x5a00000000000000ull | dp, high = 0x007f800000000000ull | dp;
    show("xpaci(tag|ptr)", tagged, xpaci(tagged));
    show("xpacd(tag|ptr)", tagged, xpacd(tagged));
    show("xpaci(bits47-55|ptr)", high, xpaci(high));
    show("xpacd(bits47-55|ptr)", high, xpacd(high));
    show("xpaclri(tag|ptr)", tagged, xpaclri(tagged));
    printf("blraa(pacia leaf)(5) = %d (want 16)\n", blraa(sia, m, 5));
    printf("ldraa(pacdza data) = 0x%llx\n", (unsigned long long)ldraa(pacdza(dp)));
    u64 base = pacdzb(dp);
    const u64 v = ldrab_pre(&base);
    printf("ldrab [pacdzb data,#8]! = 0x%llx, base %s\n", (unsigned long long)v, base == dp + 8 ? "data+8" : "OTHER");
    const u64 g1 = pacga(0x1122334455667788ull, 0x99), g2 = pacga(0x1122334455667788ull, 0x99);
    const u64 g3 = pacga(0x1122334455667788ull, 0x9a);
    printf("pacga low 32 bits zero       %s\n", (g1 & 0xffffffffu) == 0 ? "yes" : "no");
    printf("pacga repeatable             %s\n", g1 == g2 ? "yes" : "no");
    printf("pacga depends on modifier    %s\n", g1 != g3 ? "yes" : "no");
    printf("pacga nonzero                %s\n", g1 ? "yes" : "no");
    fflush(stdout);

    // a wrong modifier: what autia gives, and what a branch to it does
    pid_t pid = fork();
    if (pid == 0) {
        const u64 bad = autia(sia, m + 1);
        show("autia wrong modifier", fn, bad);
        fflush(stdout);
        int r = ((int (*)(int))(uintptr_t)bad)(5);
        printf("call through it = %d\n", r);
        fflush(stdout);
        _exit(0);
    }
    int st = 0;
    waitpid(pid, &st, 0);
    if (WIFSIGNALED(st)) printf("wrong-modifier child: signal %d\n", WTERMSIG(st));
    else printf("wrong-modifier child: exit %d\n", WEXITSTATUS(st));
    pid = fork();
    if (pid == 0) {
        printf("blraa wrong modifier(5) = %d\n", blraa(sia, m + 1, 5));
        fflush(stdout);
        _exit(0);
    }
    waitpid(pid, &st, 0);
    if (WIFSIGNALED(st)) printf("blraa-wrong child: signal %d\n", WTERMSIG(st));
    else printf("blraa-wrong child: exit %d\n", WEXITSTATUS(st));
    return 0;
}
