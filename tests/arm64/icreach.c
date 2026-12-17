// x86sim/dynarmic#7: a write into the middle of a block translated ahead of time, then an invalidation of only the
// written word, must drop that block. A short function is placed at a fixed address inside libarm64jit's persisted
// window (kCacheLo..kCacheHi, as the runtime's own code), run until translated, then one instruction in it is
// rewritten and sys_icache_invalidate covers just those 4 bytes (as libsimshim's MTLCompiler patch). The function
// starts 4 bytes before a page and the patched word is on that next page: the translator drops the blocks registered
// on the pages an invalidation touches, and a cached block was registered on the page of its first instruction only.
// Run it twice: "seed" translates the function and saves the block in the jitcache .bin at exit; the second run loads
// it from the .bin. That run writes the function with mov w0, #2 first, so "before 10" shows the cached (seed's)
// block is what runs ("before 11": not cached, nothing tested, exit 2). Then "after 49" (exit 0) is the patched code
// translated again; "after 10" (exit 1) is the cached block still running (the translator before dynarmic#7).
//   tests/arm64/run.sh tests/arm64/icreach.sim seed; tests/arm64/run.sh tests/arm64/icreach.sim
// Build: xcrun -sdk iphonesimulator clang -arch arm64 -mios-simulator-version-min=17.0 -O1 icreach.c -o icreach.sim
#include <libkern/OSCacheControl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>

#define BASE 0x2f8000000ull  // inside the persisted window, above the placed files
#define FN 0xffc             // the function's offset: one instruction before the page at 0x1000

int main(int argc, char** argv) {
    const int seed = argc > 1 && !strcmp(argv[1], "seed");
    uint32_t code[11];
    code[0] = seed ? 0x52800020u : 0x52800040u;  // mov w0, #1 (seed) / #2
    for (int i = 1; i <= 9; i++) code[i] = 0x11000400u;  // add w0, w0, #1
    code[10] = 0xd65f03c0u;  // ret
    void* p = mmap((void*)BASE, 0x4000, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0);
    if (p != (void*)BASE) {
        perror("icreach: mmap");
        return 2;
    }
    memcpy((char*)p + FN, code, sizeof code);
    mprotect(p, 0x4000, PROT_READ | PROT_EXEC);
    int (*fn)(void) = (int (*)(void))((char*)p + FN);
    int before = 0;
    for (int i = 0; i < 5; i++) before = fn();  // past the interpreter tier: translated
    if (seed) {
        printf("icreach: seeded, %d\n", before);
        return before == 10 ? 0 : 1;
    }
    if (before != 10) {
        printf("icreach: before %d: the block was not loaded from the cache, nothing tested\n", before);
        return 2;
    }
    mprotect(p, 0x4000, PROT_READ | PROT_WRITE);
    uint32_t* word = (uint32_t*)((char*)p + FN) + 2;  // the second add, at 0x1004
    *word = 0x52800540u;  // mov w0, #42
    mprotect(p, 0x4000, PROT_READ | PROT_EXEC);
    sys_icache_invalidate(word, 4);
    int after = fn();
    printf("icreach: before %d after %d\n", before, after);
    return after == 49 ? 0 : 1;
}
