// FastDispatch's idle trim (linux/arm64jit/fastdispatch_trim.h): tests/arm64/fastdispatch/run.sh runs it on
// /proc/self/maps (PROCMAP_QUERY when the kernel has it) and with -DTEST_LEGACY_MAPS on a copy of that text in a memfd,
// where the ioctl fails with ENOTTY as on a kernel without it: the run-time fallback to the maps scan.
#include <cstdio>
#include <cstdlib>
#include <sys/prctl.h>
#include <unistd.h>
#include "../../../linux/arm64jit/fastdispatch_trim.h"

// CHECK, not assert: several checks call what they test (prctl, ftruncate, write), which an NDEBUG build drops
#define CHECK(c) ((c) ? (void)0 : (std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, #c), std::exit(1)))

int main() {
    using a64::FastDispatchTrim;
    constexpr size_t len = 65536;
    auto *page = (unsigned char *)mmap(nullptr, 3 * len, PROT_READ | PROT_WRITE,
                                      MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    CHECK(page != MAP_FAILED);
    auto name_range = [](unsigned char *p, const char *s) {
        return prctl(PR_SET_VMA, PR_SET_VMA_ANON_NAME, p, len, s);
    };
    if (name_range(page, "a64:fastdispatch")) {
        puts("SKIP: anonymous VMA naming unavailable");
        return 77;
    }

    // A file whose path contains the label must not lose private writes.
    int fd = memfd_create(FastDispatchTrim::name, MFD_CLOEXEC);
    CHECK(fd >= 0 && ftruncate(fd, len) == 0);
    auto *other = (unsigned char *)mmap(nullptr, len, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
    CHECK(other != MAP_FAILED);
    close(fd);
    *other = 17;

    FastDispatchTrim table;
    auto open_maps = [] {
        FILE *f = fopen("/proc/self/maps", "re");
        CHECK(f);
#ifdef TEST_LEGACY_MAPS
        FILE *copy = fdopen(memfd_create("maps", MFD_CLOEXEC), "w+e");
        CHECK(copy);
        char buf[4096];
        for (size_t n; (n = fread(buf, 1, sizeof buf, f));) CHECK(fwrite(buf, 1, n, copy) == n);
        fclose(f);
        rewind(copy);
        f = copy;
#endif
        return f;
    };
    auto trim = [&] {
        FILE *f = open_maps();
        table.trim(f);
        const long count = ftell(f);
        fclose(f);
        CHECK(*other == 17);
        return count;
    };
    *page = 10;
    CHECK(trim() > 0 && !*page && table.lo == (unsigned long)page);
    CHECK(table.hi == table.lo + len);
    *page = 11;
    const long bytes = trim();
    CHECK(!*page);
    // A kernel with PROCMAP_QUERY should not consume any maps text on a cache hit; the fallback reads it all.
    a64::ProcmapQuery q{};
    q.query_addr = (unsigned long)page;
    FILE *f = open_maps();
    const bool queried = a64::procmap_query(fileno(f), q) == 0;
    fclose(f);
    CHECK(queried == table.queried && (queried ? bytes == 0 : bytes > 0));
#ifdef TEST_LEGACY_MAPS
    CHECK(!queried);
#endif
    printf("%s: maps bytes on repeat: %ld\n", queried ? "PROCMAP_QUERY" : "maps scan", bytes);

    // Reuse the address for unrelated data. A stale hint must never trim it.
    CHECK(name_range(page, "unrelated") == 0);
    *page = 12;
    CHECK(trim() > 0 && *page == 12 && !table.lo);
    auto *second = page + 2 * len;
    CHECK(name_range(second, "a64:fastdispatch") == 0);
    *second = 13;
    CHECK(trim() > 0 && *page == 12 && !*second && table.lo == (unsigned long)second);

    // Shrink the cached range by moving its start. It must be discovered again.
    const size_t half = len / 2;
    CHECK(prctl(PR_SET_VMA, PR_SET_VMA_ANON_NAME, second, half, "unrelated") == 0);
    second[0] = second[half] = 14;
    CHECK(trim() > 0 && second[0] == 14 && !second[half] && table.lo == (unsigned long)(second + half));
    // Multiple regions on a full scan must not become a partial shortcut.
    CHECK(name_range(second, "a64:fastdispatch") == 0);
    CHECK(name_range(page, "a64:fastdispatch") == 0);
    *page = *second = 14;
    CHECK(trim() > 0 && !*page && !*second && !table.lo);
    CHECK(munmap(page, 3 * len) == 0 && munmap(other, len) == 0);
    puts("fastdispatch trim ok");
}
