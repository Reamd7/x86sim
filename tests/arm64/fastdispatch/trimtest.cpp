// clang++ -std=c++20 -O2 tests/arm64/fastdispatch/trimtest.cpp -o "$TMPDIR/trimtest" && "$TMPDIR/trimtest"
// Repeat with -DTEST_LEGACY_MAPS to exercise the path without PROCMAP_QUERY.
#include <cassert>
#include <linux/fs.h>
#include <sys/prctl.h>
#include <unistd.h>
#ifdef TEST_LEGACY_MAPS
#undef PROCMAP_QUERY
#endif
#include "../../../linux/arm64jit/fastdispatch_trim.h"

int main() {
    using a64::FastDispatchTrim;
    constexpr size_t len = 65536;
    auto *page = (unsigned char *)mmap(nullptr, 3 * len, PROT_READ | PROT_WRITE,
                                      MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    assert(page != MAP_FAILED);
    auto name_range = [](unsigned char *p, const char *s) {
        return prctl(PR_SET_VMA, PR_SET_VMA_ANON_NAME, p, len, s);
    };
    if (name_range(page, "a64:fastdispatch")) {
        puts("SKIP: anonymous VMA naming unavailable");
        return 77;
    }

    // A file whose path contains the label must not lose private writes.
    int fd = memfd_create(FastDispatchTrim::name, MFD_CLOEXEC);
    assert(fd >= 0 && ftruncate(fd, len) == 0);
    auto *other = (unsigned char *)mmap(nullptr, len, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
    assert(other != MAP_FAILED);
    close(fd);
    *other = 17;

    FastDispatchTrim table;
    auto trim = [&] {
        FILE *f = fopen("/proc/self/maps", "re");
        assert(f);
        table.trim(f);
        const long count = ftell(f);
        fclose(f);
        assert(*other == 17);
        return count;
    };
    *page = 10;
    assert(trim() > 0 && !*page && table.lo == (unsigned long)page);
    assert(table.hi == table.lo + len);
    *page = 11;
    const long bytes = trim();
    assert(!*page);
#ifdef PROCMAP_QUERY
    // Supported kernels should not consume any maps text on a cache hit.
    procmap_query q{};
    q.size = sizeof q;
    q.query_addr = (unsigned long)page;
    FILE *f = fopen("/proc/self/maps", "re");
    assert(f);
    if (ioctl(fileno(f), PROCMAP_QUERY, &q) == 0) assert(bytes == 0);
    fclose(f);
#else
    assert(bytes > 0);
#endif
    printf("maps bytes on repeat: %ld\n", bytes);

    // Reuse the address for unrelated data. A stale hint must never trim it.
    assert(name_range(page, "unrelated") == 0);
    *page = 12;
    assert(trim() > 0 && *page == 12 && !table.lo);
    auto *second = page + 2 * len;
    assert(name_range(second, "a64:fastdispatch") == 0);
    *second = 13;
    assert(trim() > 0 && *page == 12 && !*second && table.lo == (unsigned long)second);

    // Shrink the cached range by moving its start. It must be discovered again.
    const size_t half = len / 2;
    assert(prctl(PR_SET_VMA, PR_SET_VMA_ANON_NAME, second, half, "unrelated") == 0);
    second[0] = second[half] = 14;
    assert(trim() > 0 && second[0] == 14 && !second[half] && table.lo == (unsigned long)(second + half));
    // Multiple regions on a full scan must not become a partial shortcut.
    assert(name_range(second, "a64:fastdispatch") == 0);
    assert(name_range(page, "a64:fastdispatch") == 0);
    *page = *second = 14;
    assert(trim() > 0 && !*page && !*second && !table.lo);
    assert(munmap(page, 3 * len) == 0 && munmap(other, len) == 0);
    puts("fastdispatch trim ok");
}
