// The .live profile (linux/arm64jit/live_profile.h): read, merge, write. tests/arm64/liveprofile/run.sh; no simulator
// or cache files needed.
#include "../../../linux/arm64jit/live_profile.h"
#include <cstdio>
#include <cstdlib>
#include <map>
#include <random>

// CHECK, not assert: several checks call what they test (write, fclose), which an NDEBUG build drops
#define CHECK(c) ((c) ? (void)0 : (std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, #c), std::exit(1)))

using namespace a64::live;

static Profile load(std::vector<Record> disk, bool v2, size_t count) {
    auto *f = fmemopen(disk.data(), disk.size() * sizeof(Record), "rb");
    CHECK(f);
    auto p = read(f, count, v2, 8);
    std::fclose(f);
    return p;
}

int main() {
    // Unsorted, repeated, expired and truncated input. Legacy records have
    // no age or flags and used to contain only live translations.
    std::vector<Record> disk = {{{3, 1, 7}, 0}, {{2, 0, 8}, 0}, {{1, 0, 2}, 0}, {{1, 1, 1}, 0}};
    auto p = load(disk, true, 6);
    merge(p, {}, {});
    CHECK(p.size() == 2 && p[0].desc == 1 && p[0].age == 2 && p[0].flags == 1);
    CHECK(p[1].desc == 3 && p[1].age == 8);
    p = load(disk, false, disk.size());
    merge(p, {3, 0, 3}, {UINT64_MAX, 2, 4, 4, 3});
    CHECK(p.size() == 6 && p[0].desc == 0 && p[5].desc == UINT64_MAX);
    CHECK(p[1].age == 1 && p[1].flags == 1 && p[2].age == 0 && p[2].flags == 1);
    CHECK(p[3].flags == 1 && p[4].flags == 0 && p[5].flags == 0);

    // Compare successive saves against the original keyed union. Check
    // every field across several I/O batches, including the reserved bytes.
    std::map<std::uint64_t, Entry> expected;
    p.clear();
    std::mt19937 rng{42};
    for (int session = 0; session < 14; ++session) {
        if (session) {
            p = load(disk, true, disk.size());
            std::erase_if(expected, [](auto &kv) { return ++kv.second.age > 8; });
        }
        for (int save = 0; save < 3; ++save) {
            Descriptors translated, used;
            for (int i = 0; i < 500; ++i) {
                const auto a = rng() % 5000, b = rng() % 5000;
                translated.push_back(a);
                used.push_back(b);
                expected[a] = {a, 1, 0};
                expected[b].desc = b;
                expected[b].age = 0;
            }
            merge(p, translated, used);
            CHECK(p.size() == expected.size());
            disk.assign(p.size() + 1, {{0, 0, 0}, UINT64_MAX});
            auto *f = fmemopen(disk.data(), disk.size() * sizeof(Record), "wb");
            CHECK(f);
            size_t live_count, current;
            CHECK(write(f, p, live_count, current));
            CHECK(std::ftell(f) == static_cast<long>(24 * p.size()));
            CHECK(std::fclose(f) == 0);
            disk.resize(p.size());
            size_t i = 0, live = 0, active = 0;
            for (const auto &[key, e] : expected) {
                const auto &r = disk[i++];
                CHECK(r.entry.desc == key && r.entry.flags == e.flags && r.entry.age == e.age && r.reserved == 0);
                live += e.flags & 1;
                active += e.age == 0;
            }
            CHECK(live == live_count && active == current);
        }
    }
}
